//! Общая модель трека (SoundCloud).

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Source {
    Sc,
}

/// Данные SoundCloud-трека, нужные для получения потока в момент запуска.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ScMeta {
    /// URL transcoding-эндпоинта (api-v2 .../media/...).
    pub transcoding_url: String,
    #[serde(default)]
    pub progressive: bool,
    /// track_authorization из ответа поиска (опционально).
    pub track_authorization: Option<String>,
    /// client_id, с которым нашли трек.
    pub client_id: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Track {
    pub source: Source,
    pub id: i64,
    #[serde(default)]
    pub owner_id: i64,
    pub artist: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<String>,
    pub duration: u32, // секунды
    /// Прямая ссылка на mp3. Для SoundCloud пустая.
    #[serde(default)]
    pub url: String,
    /// Метаданные SoundCloud.
    pub sc: Option<ScMeta>,
}

impl Track {
    pub fn full_id(&self) -> String {
        format!("sc_{}", self.id)
    }
}
