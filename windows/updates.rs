//! Stable Windows update metadata. Nothing here downloads or runs an installer.
use semver::Version;
use serde::Deserialize;

const REPOSITORY: &str = "https://github.com/sinkies-gnev/gnevify";
const MAX_FEED_BYTES: usize = 16 * 1024;
const MAX_NOTES_BYTES: usize = 4 * 1024;

#[derive(Debug)]
struct Release {
    version: Version,
    page: String,
    notes: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CheckError {
    Unavailable,
    InvalidFeed,
    TooLarge,
}

// Other platforms share this feed. Validate only the Windows entry here.
#[derive(Deserialize)]
struct Feed {
    schema: u32,
    windows: WindowsRelease,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WindowsRelease {
    version: String,
    url: String,
    notes: String,
}

fn parse(body: &[u8], current: &str) -> Result<Option<Release>, CheckError> {
    if body.len() > MAX_FEED_BYTES {
        return Err(CheckError::TooLarge);
    }
    let Feed { schema, windows } =
        serde_json::from_slice(body).map_err(|_| CheckError::InvalidFeed)?;
    if schema != 1 || windows.notes.len() > MAX_NOTES_BYTES || windows.notes.chars().any(|c| {
        (c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
            || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return Err(CheckError::InvalidFeed);
    }
    let version = Version::parse(&windows.version).map_err(|_| CheckError::InvalidFeed)?;
    let current = Version::parse(current).map_err(|_| CheckError::InvalidFeed)?;
    if !version.pre.is_empty() || !version.build.is_empty() {
        return Err(CheckError::InvalidFeed);
    }

    // Match the raw URL exactly. Don't accept URL canonicalization, arbitrary
    // destinations, query strings, credentials, or other release assets.
    let tag = windows.url
        .strip_prefix(concat!("https://github.com/sinkies-gnev/gnevify", "/releases/download/"))
        .and_then(|s| s.strip_suffix("/gnevify-windows.exe"))
        .ok_or(CheckError::InvalidFeed)?;
    let digits = tag.strip_prefix("updates-v").ok_or(CheckError::InvalidFeed)?;
    if digits.is_empty() || digits.len() > 9 || digits.starts_with('0')
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(CheckError::InvalidFeed);
    }
    Ok(version.cmp_precedence(&current).is_gt().then(|| Release {
        version,
        page: format!("{REPOSITORY}/releases/tag/{tag}"),
        notes: windows.notes,
    }))
}

const FEED_URL: &str =
    "https://raw.githubusercontent.com/sinkies-gnev/gnevify/main/updates/stable.json";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

fn metadata_client(https_only: bool) -> Result<reqwest::blocking::Client, CheckError> {
    use std::time::Duration;

    let client = reqwest::blocking::Client::builder()
        .https_only(https_only)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(REQUEST_TIMEOUT)
        .user_agent(concat!("GNEVIFY/", env!("CARGO_PKG_VERSION")));
    // HTTP is used only by loopback fixtures. Never send those requests to a proxy.
    let client = if https_only {
        client
    } else {
        client.no_proxy()
    };
    client.build().map_err(|_| CheckError::Unavailable)
}

fn fetch(client: &reqwest::blocking::Client, url: &str, current: &str) -> CheckResult {
    use std::io::Read;

    let response = client
        .get(url)
        // Set the async-layer deadline as well as the blocking client read timeout.
        .timeout(REQUEST_TIMEOUT)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .map_err(|_| CheckError::Unavailable)?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(CheckError::Unavailable);
    }
    if response
        .content_length()
        .is_some_and(|len| len > MAX_FEED_BYTES as u64)
    {
        return Err(CheckError::TooLarge);
    }
    let mut body = Vec::new();
    response
        .take((MAX_FEED_BYTES + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|_| CheckError::Unavailable)?;
    parse(&body, current)
}

type CheckResult = Result<Option<Release>, CheckError>;

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Release),
    Failed(CheckError),
}

#[derive(Default)]
pub(crate) struct UpdateDialog {
    state: State,
    open: bool,
    show_available: bool,
    initial_focus_set: bool,
    pending: Option<std::sync::mpsc::Receiver<CheckResult>>,
}

impl UpdateDialog {
    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    fn begin(&mut self, manual: bool) -> bool {
        self.open |= manual;
        self.show_available |= manual;
        if matches!(self.state, State::Checking) {
            return false;
        }
        self.state = State::Checking;
        self.show_available = true;
        true
    }

    fn finish(&mut self, result: CheckResult) {
        self.state = match result {
            Ok(Some(release)) => {
                self.open |= self.show_available;
                State::Available(release)
            }
            Ok(None) => State::Current,
            Err(error) => State::Failed(error),
        };
    }

    fn dismiss(&mut self) {
        self.open = false;
        self.show_available = false;
        self.initial_focus_set = false;
    }

    pub(crate) fn check(&mut self, ctx: &egui::Context, manual: bool) {
        if !self.begin(manual) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("gnevify-update-check".into())
            .spawn(move || {
                let result = metadata_client(true)
                    .and_then(|client| fetch(&client, FEED_URL, CURRENT_VERSION));
                let _ = tx.send(result);
                ctx.request_repaint();
            }) {
            Ok(_) => self.pending = Some(rx),
            Err(_) => self.finish(Err(CheckError::Unavailable)),
        }
    }

    pub(crate) fn poll(&mut self) {
        use std::sync::mpsc::TryRecvError;

        let Some(rx) = &self.pending else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(CheckError::Unavailable),
        };
        self.pending = None;
        self.finish(result);
    }
}

impl UpdateDialog {
    pub(crate) fn draw(&mut self, ctx: &egui::Context) {
        use egui::{
            Align2, Area, Color32, Frame, Id, Key, Margin, Modifiers, Order, RichText, Rounding,
            Sense, Stroke, Vec2, Window,
        };

        if !self.open {
            return;
        }
        if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            self.dismiss();
            return;
        }

        let screen = ctx.screen_rect();
        Area::new(Id::new("update_scrim"))
            .order(Order::Middle)
            .fixed_pos(screen.min)
            .fade_in(false)
            .sense(Sense {
                click: true,
                drag: true,
                focusable: false,
            })
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::hover());
                ui.painter()
                    .rect_filled(rect, 0.0, Color32::from_black_alpha(172));
            });

        let mut close = false;
        let mut retry = false;
        let width = (screen.width() - 72.0).clamp(220.0, 440.0);
        Window::new("Обновление GNEVIFY")
            .id(Id::new("update_dialog"))
            .title_bar(false)
            .resizable(false)
            .fade_in(false)
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(egui::vec2(width, 0.0))
            .frame(Frame::default()
                .fill(crate::CARD)
                .rounding(Rounding::same(16.0))
                .stroke(Stroke::new(1.0_f32, crate::line()))
                .inner_margin(Margin::same(20.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading(RichText::new("Обновление GNEVIFY").strong());
                    // The dismiss action precedes all state-dependent widgets, keeping its ID stable.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let response = ui.button(if matches!(self.state, State::Available(_)) { "Позже" } else { "Закрыть" });
                        if !self.initial_focus_set && ui.is_visible() {
                            response.request_focus();
                            self.initial_focus_set = true;
                        }
                        close = response.clicked();
                    });
                });
                ui.label(RichText::new(format!("Текущая версия: {CURRENT_VERSION}")).color(crate::SUBTLE));
                ui.add_space(10.0);
                match &self.state {
                    State::Idle | State::Checking => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Проверяем обновления…");
                        });
                    }
                    State::Current => { ui.label("У вас актуальная версия."); }
                    State::Failed(error) => {
                        ui.label(match error {
                            CheckError::Unavailable => "Не удалось проверить обновления. Проверьте подключение и повторите попытку.",
                            CheckError::InvalidFeed | CheckError::TooLarge => "Не удалось проверить обновления: получены некорректные данные.",
                        });
                    }
                    State::Available(release) => {
                        ui.label(RichText::new(format!("Доступна версия {}", release.version)).strong());
                        if !release.notes.trim().is_empty() {
                            ui.add_space(6.0);
                            egui::ScrollArea::vertical()
                                .id_salt("update_notes")
                                .max_height((screen.height() - 300.0).clamp(48.0, 150.0))
                                .auto_shrink([false, true])
                                .show(ui, |ui| { ui.add(egui::Label::new(&release.notes).wrap()); });
                        }
                        ui.add_space(8.0);
                        ui.label("На странице официального релиза скачайте gnevify.exe. Перед заменой закройте приложение и сохраните копию старого файла.");
                        ui.label(RichText::new("GNEVIFY не скачивает и не запускает обновление автоматически.").color(crate::SUBTLE));
                    }
                }
                if let State::Available(release) = &self.state {
                    ui.add_space(12.0);
                    if ui.button("Открыть страницу релиза").clicked() {
                        ctx.open_url(egui::OpenUrl::new_tab(&release.page));
                    }
                } else if matches!(self.state, State::Failed(_)) {
                    ui.add_space(12.0);
                    retry = ui.button("Повторить").clicked();
                }
            });
        if close {
            self.dismiss();
        } else if retry {
            self.check(ctx, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(version: &str, url: &str, notes: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "schema": 1, "windows": {"version": version, "url": url, "notes": notes}
        }))
        .unwrap()
    }

    const URL: &str =
        "https://github.com/sinkies-gnev/gnevify/releases/download/updates-v2/gnevify-windows.exe";

    #[test]
    fn reads_windows_release_from_shared_feed() {
        let mut feed: serde_json::Value =
            serde_json::from_slice(&document("2.2.1", URL, "Новая версия")).unwrap();
        for platform in ["android", "ios", "macos"] {
            feed[platform] = serde_json::json!({
                "version": "1.4.4", "url": "https://example.invalid", "notes": ""
            });
        }
        let body = serde_json::to_vec(&feed).unwrap();
        assert!(matches!(parse(&body, "2.2.0"), Ok(Some(release)) if release.version.to_string() == "2.2.1"));
        assert!(matches!(parse(&body, "2.2.1"), Ok(None)));
        assert!(matches!(parse(&body, "2.2.2"), Ok(None)));

        feed["windows"]["unexpected"] = serde_json::json!(true);
        assert!(matches!(parse(&serde_json::to_vec(&feed).unwrap(), "2.2.0"), Err(CheckError::InvalidFeed)));
    }

    #[test]
    fn checks_stable_semver_and_never_offers_equal_or_older_versions() {
        let body = document("2.10.0", URL, "Новая версия");
        assert!(
            matches!(parse(&body, "2.2.0"), Ok(Some(release)) if release.page == "https://github.com/sinkies-gnev/gnevify/releases/tag/updates-v2" && release.notes == "Новая версия")
        );
        assert!(matches!(parse(&body, "2.10.0"), Ok(None)));
        assert!(matches!(parse(&body, "2.11.0"), Ok(None)));
        for invalid in ["v2.10.0", "2.10.0-rc.1", "2.10.0+other", "2.010.0"] {
            assert!(
                parse(&document(invalid, URL, ""), "2.2.0").is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn rejects_urls_other_than_the_exact_matching_release_asset() {
        for url in [
            URL.replace("https:", "http:"),
            URL.replace("github.com", "github.com.evil.invalid"),
            URL.replace("github.com", "github.com@evil.invalid"),
            URL.replace("github.com", "github.com:443"),
            URL.replace("sinkies-gnev", "other"),
            URL.replace("/updates-v2/", "/v2.9.0/"),
            URL.replace("/updates-v2/", "/updates-v02/"),
            URL.replace("gnevify-windows.exe", "other.exe"),
            URL.replace("gnevify-windows.exe", "%67nevify.exe"),
            format!("{URL}?download=1"),
            format!("{URL}#a"),
            format!("{URL}\n"),
        ] {
            assert!(
                parse(&document("2.10.0", &url, ""), "2.2.0").is_err(),
                "{url:?}"
            );
        }

    }

    #[test]
    fn rejects_oversized_and_malformed_metadata() {
        assert!(matches!(
            parse(&vec![b' '; MAX_FEED_BYTES + 1], "2.2.0"),
            Err(CheckError::TooLarge)
        ));
        assert!(
            parse(
                &document("2.10.0", URL, &"x".repeat(MAX_NOTES_BYTES + 1)),
                "2.2.0"
            )
            .is_err()
        );
        assert!(parse(&document("2.10.0", URL, "hidden\u{202e}text"), "2.2.0").is_err());
        assert!(parse(&document("2.10.0", URL, "two\nlines"), "2.2.0").is_ok());
        for invalid in [
            r#"{"schema":2,"windows":{}}"#,
            r#"{"schema":1,"windows":null}"#,
            "{",
        ] {
            assert!(parse(invalid.as_bytes(), "2.2.0").is_err());
        }
    }

    #[test]
    fn automatic_check_is_silent_unless_it_finds_an_update() {
        let mut dialog = UpdateDialog::default();
        assert!(dialog.begin(false));
        assert!(!dialog.is_open());
        dialog.finish(Err(CheckError::Unavailable));
        assert!(!dialog.is_open());
        assert!(dialog.begin(false));
        dialog.finish(Ok(None));
        assert!(!dialog.is_open());
        assert!(dialog.begin(false));
        assert!(!dialog.is_open());
        dialog.finish(parse(&document("2.10.0", URL, ""), "2.2.0"));
        assert!(dialog.is_open());
        assert!(matches!(dialog.state, State::Available(_)));
    }

    #[test]
    fn manual_check_joins_an_existing_request_and_can_be_dismissed() {
        let mut dialog = UpdateDialog::default();
        assert!(dialog.begin(false));
        assert!(!dialog.begin(true));
        assert!(dialog.is_open());
        assert!(matches!(dialog.state, State::Checking));
        dialog.dismiss();
        dialog.finish(parse(&document("2.10.0", URL, ""), "2.2.0"));
        assert!(!dialog.is_open());
        assert!(dialog.begin(true));
        assert!(dialog.is_open());
        dialog.finish(Ok(None));
        assert!(matches!(dialog.state, State::Current));
        assert!(dialog.begin(true));
        dialog.finish(Err(CheckError::InvalidFeed));
        assert!(matches!(
            dialog.state,
            State::Failed(CheckError::InvalidFeed)
        ));
    }

    fn serve_once(response: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/stable.json", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let worker = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && std::time::Instant::now() < deadline =>
                    {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(e) => panic!("metadata request did not reach the fixture: {e}"),
                }
            };
            // Accepted sockets can inherit the listener's nonblocking mode on Windows.
            stream.set_nonblocking(false).unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut req = BufReader::new(&stream);
            let mut line = String::new();
            assert!(req.read_line(&mut line).unwrap() > 0);
            assert_eq!(line.trim_end(), "GET /stable.json HTTP/1.1");
            assert!(req.lines().any(|line| line.unwrap().is_empty()));
            let _ = stream.write_all(&response);
        });
        (url, worker)
    }

    #[test]
    fn http_checker_reads_metadata_and_blocks_redirects_and_oversized_streams() {
        let client = metadata_client(false).unwrap();
        let raw = document("2.10.0", URL, "");
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            raw.len()
        );
        let (url, server) = serve_once([header.as_bytes(), &raw].concat());
        assert!(
            matches!(fetch(&client, &url, "2.2.0"), Ok(Some(release)) if release.version.to_string() == "2.10.0")
        );
        server.join().unwrap();

        let redirect = b"HTTP/1.1 302 Found\r\nLocation: https://raw.githubusercontent.com/other/project/main/stable.json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec();
        let (url, server) = serve_once(redirect);
        assert!(matches!(
            fetch(&client, &url, "2.2.0"),
            Err(CheckError::Unavailable)
        ));
        server.join().unwrap();

        let header = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n";
        let (url, server) =
            serve_once([header.as_slice(), &vec![b' '; MAX_FEED_BYTES + 1]].concat());
        assert!(matches!(
            fetch(&client, &url, "2.2.0"),
            Err(CheckError::TooLarge)
        ));
        server.join().unwrap();

        assert!(matches!(
            fetch(
                &metadata_client(true).unwrap(),
                "http://127.0.0.1:1",
                "2.2.0"
            ),
            Err(CheckError::Unavailable)
        ));
    }

    fn frame(
        dialog: &mut UpdateDialog,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 620.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| dialog.draw(ctx),
        )
    }

    fn key(key: egui::Key) -> Vec<egui::Event> {
        [true, false]
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .into()
    }

    #[test]
    fn egui_only_opens_release_page_after_explicit_action() {
        let ctx = egui::Context::default();
        let mut dialog = UpdateDialog::default();
        assert!(dialog.begin(false));
        dialog.finish(parse(&document("2.10.0", URL, "New release"), "2.2.0"));
        assert!(
            frame(&mut dialog, &ctx, vec![])
                .platform_output
                .open_url
                .is_none()
        );
        let output = frame(&mut dialog, &ctx, vec![]);
        assert!(output.platform_output.open_url.is_none());
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "Открыть страницу релиза" => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("native egui release action should be painted");

        let pointer = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(
            frame(
                &mut dialog,
                &ctx,
                vec![egui::Event::PointerMoved(pos), pointer(true)]
            )
            .platform_output
            .open_url
            .is_none()
        );
        let output = frame(&mut dialog, &ctx, vec![pointer(false)]);
        let opened = output
            .platform_output
            .open_url
            .expect("click should open a URL");
        assert_eq!(
            opened.url,
            "https://github.com/sinkies-gnev/gnevify/releases/tag/updates-v2"
        );
    }

    #[test]
    fn egui_escape_dismisses_check_without_opening_browser() {
        let ctx = egui::Context::default();
        let mut dialog = UpdateDialog::default();
        assert!(dialog.begin(true));
        frame(&mut dialog, &ctx, vec![]);
        frame(&mut dialog, &ctx, vec![]);
        let output = frame(&mut dialog, &ctx, key(egui::Key::Escape));
        assert!(output.platform_output.open_url.is_none());
        assert!(!dialog.is_open());
    }

    #[test]
    fn egui_enter_defaults_to_dismiss_not_browser() {
        let ctx = egui::Context::default();
        let mut dialog = UpdateDialog::default();
        assert!(dialog.begin(false));
        dialog.finish(parse(&document("2.10.0", URL, "New release"), "2.2.0"));
        frame(&mut dialog, &ctx, vec![]);
        frame(&mut dialog, &ctx, vec![]);
        let output = frame(&mut dialog, &ctx, key(egui::Key::Enter));
        assert!(output.platform_output.open_url.is_none());
        assert!(
            !dialog.is_open(),
            "the safe dismissal action should have keyboard focus"
        );
    }

    #[test]
    fn egui_manual_result_keeps_safe_keyboard_focus_when_open_action_appears() {
        let ctx = egui::Context::default();
        let mut dialog = UpdateDialog::default();
        assert!(dialog.begin(true));
        frame(&mut dialog, &ctx, vec![]);
        frame(&mut dialog, &ctx, vec![]);
        dialog.finish(parse(&document("2.10.0", URL, "New release"), "2.2.0"));
        let output = frame(&mut dialog, &ctx, key(egui::Key::Enter));
        assert!(output.platform_output.open_url.is_none());
        assert!(!dialog.is_open(), "focus should stay on the dismiss action");
    }
}
