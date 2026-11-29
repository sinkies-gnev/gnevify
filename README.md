# GNEVIFY

Музыкальный плеер SoundCloud для Windows, Android и iPhone.

| Платформа | Исходники | Сборка |
| --- | --- | --- |
| Windows | [`windows/`](windows/) | Rust, MSVC и Windows SDK |
| Android | [`android/`](android/) | Python, JDK и Android SDK; APK |
| iPhone | [`ios/`](ios/) | Xcode или GitHub Actions; неподписанный IPA для AltStore |

Мобильные версии используют одинаковый интерфейс в локальном WebView, без отдельного хостинга. Настройки и медиатека хранятся на устройстве. Для SoundCloud и импорта плейлистов нужен интернет. Метаданные из Яндекс Музыки и Spotify используются для поиска совпадений в SoundCloud.

См. инструкции по сборке в соответствующей папке. Учётные данные, файлы подписи и готовые бинарники в исходники не входят.
