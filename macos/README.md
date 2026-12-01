# GNEVIFY для macOS

Приложение для macOS 13 Ventura и новее с нативным окном AppKit и общим плеером GNEVIFY в WKWebView. Один DMG подходит для Apple Silicon и Intel. Интерфейс и медиатека открываются без сервера. Для поиска и воспроизведения нужна сеть.

## Скачать и установить

1. Открой успешный запуск **Build macOS DMG** на вкладке **Actions** и скачай артефакт **GNEVIFY-macOS**. Распакуй ZIP, чтобы получить `GNEVIFY-macOS.dmg`.
2. Открой DMG и перетащи `GNEVIFY.app` в папку `Applications`. Запускай установленное приложение из этой папки.
3. Сборка использует подпись ad hoc. Если Gatekeeper заблокирует первый запуск, после попытки открытия выбери **Системные настройки → Конфиденциальность и безопасность → Открыть всё равно**. Разрешай запуск только для сборки, которой доверяешь. [Инструкция Apple](https://support.apple.com/guide/mac-help/mh40617/mac).

Публичная сборка поставляется с пустой конфигурацией каталога. Для поиска, волны и потокового воспроизведения открой **GNEVIFY → Настроить каталог…** (`⌘,`) и введи разрешённый публичный Client ID SoundCloud из своей конфигурации GNEVIFY. Поле принимает 32 латинские буквы или цифры. Приложение хранит значение в настройках текущего пользователя Mac. Плейлисты, лайки и параметры звука сохраняются отдельно через постоянное хранилище WebKit. Пустое поле отключает каталог. Сборка и GitHub Actions не требуют Apple-аккаунта, Client ID или других секретов.

В меню **Плеер** доступны поиск (`⌘F`), экран текущего трека (`⌘L`), воспроизведение или пауза (`⌘P`) и переключение треков (`⌘[` и `⌘]`). JSON-плейлисты можно открывать и экспортировать из медиатеки.

## Собрать на GitHub Actions

- Изменения в `macos/`, общих `ios/web/`, файле транспорта, иконке или самом workflow запускают сборку при попадании в `main`. Для ручной сборки после добавления workflow в ветку по умолчанию открой **Actions → Build macOS DMG → Run workflow**.
- Задание `macos-15` проверяет входные файлы и тесты, собирает и монтирует DMG, проверяет подпись приложения и наличие `arm64` и `x86_64`. Затем открывает установленный в образе WKWebView, проверяет ответ нативного моста, создание плейлиста и его сохранение при перезагрузке страницы, и убеждается, что время воспроизведения локального тестового аудио растёт. Живой каталог и Gatekeeper требуют проверки на пользовательском Mac.
- Артефакт **GNEVIFY-macOS** хранится до 14 дней. Из командной строки GitHub CLI:

  ```sh
  gh workflow run build-macos.yml --ref main
  gh run list --workflow build-macos.yml --limit 5
  gh run watch RUN_ID --exit-status
  gh run download RUN_ID -n GNEVIFY-macOS -D macos/dist
  ```

## Собрать локально на Mac

Установи Xcode или Xcode Command Line Tools и Python 3. Из корня репозитория:

```sh
python3 -B macos/build.py --check
python3 -B macos/build.py
```

Результат находится по пути `macos/dist/GNEVIFY-macOS.dmg`. Скрипт упаковывает выбранные ресурсы из `ios/web/` и использует Swift-транспорт и исходную иконку iOS. Конфигурация `ios/web/provider.js` не копируется. Та же защита действует при `--web-source /path/to/web`. Для полностью локальной проверки можно выполнить `cd macos && python3 -B -m unittest discover -s tests -v && node --test tests/test_shell.cjs tests/test_updates.cjs`.

## Обновления

Обычный DMG (в том числе артефакт CI) не требует Sparkle, Apple-аккаунта или ключей. После запуска и по команде **GNEVIFY → Проверить обновления…** приложение проверяет `updates/stable.json` из публичного репозитория. Только более новая версия macOS с DMG из релиза `updates-vN` открывает тёмное уведомление с кнопками **Скачать DMG** и **Позже**. Ссылка открывается в системном браузере; загрузки, установки и перезапуска без участия пользователя нет. Фоновая проверка не показывает ошибку, если feed ещё не опубликован. Публичный release и feed должны существовать, чтобы обновление стало доступно.

### Sparkle: локальная проверка на Mac

Дополнительный режим использует [Sparkle 2.10.1](https://github.com/sparkle-project/Sparkle/releases/tag/2.10.1) и отдельный XML appcast. Это не `stable.json`. Скачай официальный `Sparkle-2.10.1.tar.xz`: `build.py` сверяет SHA-256 до распаковки. Распакуй этот же архив отдельно, чтобы взять `bin/generate_keys` и `bin/generate_appcast`. Не используй публичный тестовый ключ из CI для установки или релиза.

Из корня полного репозитория на Mac, замени пути к архиву и распакованным инструментам:

```sh
archive=/absolute/path/Sparkle-2.10.1.tar.xz
sparkle=/absolute/path/to/unpacked-sparkle
account=gnevify-local-test
"$sparkle/bin/generate_keys" --account "$account"
# Скопируй только показанный SUPublicEDKey, не приватный ключ:
public_key='PASTE_SUPublicEDKey_HERE'
work="$(mktemp -d)"
mkdir "$work/serve"
build_sparkle() {
  python3 -B macos/build.py --sparkle-archive "$archive" --sparkle-local-test \
    --sparkle-feed http://localhost:8765/appcast.xml --sparkle-public-key "$public_key" "$@"
}
build_sparkle --version 1.1.0 --build-number 2 --output "$work/bootstrap.dmg"
build_sparkle --version 1.1.1 --build-number 3 --output "$work/serve/GNEVIFY-macOS.dmg"
"$sparkle/bin/generate_appcast" --account "$account" --maximum-deltas 0 \
  --download-url-prefix http://localhost:8765/ "$work/serve"
python3 -m http.server 8765 --bind localhost --directory "$work/serve"
```

Открой `bootstrap.dmg`, скопируй его `GNEVIFY.app` в отдельную доступную для записи папку (не поверх обычной GNEVIFY), затем запусти копию. Локальный режим использует `com.gnevify.macos.updatertest` и разрешает HTTP только для локальной сети через ATS; appcast для этого режима должен быть по адресу `http://localhost:<port>/…`. Сначала проверь появление тёмного уведомления, **Позже** и повторное открытие через меню. Затем установи обновление через интерфейс Sparkle и проверь после перезапуска, что **О GNEVIFY** показывает `1.1.1`. В отрицательных тестах обслужи архив с изменённым байтом без пересоздания подписи (установка должна быть отклонена); проверь отсутствие обновления с appcast, содержащим только текущий build, и ошибку ручной проверки при остановленном сервере. Для повторной установки используй новую копию bootstrap-приложения. На CI проверяются сборка, вложенные подписи, запуск и тёмное уведомление с фикстурой, не загрузка и не установка.

### Sparkle: требования для будущего публичного релиза

- Отдельным ручным DMG сначала доставь версию с уже встроенными Sparkle, HTTPS appcast и **публичным** Ed25519-ключом. Обычная сборка с `stable.json` не превращается в Sparkle-сборку без этой установки. У `--sparkle-feed` может быть URL `https://raw.githubusercontent.com/sinkies-gnev/gnevify/main/updates/appcast.xml`; enclosure в appcast может ссылаться на конечный DMG в GitHub Releases. Отдельный хостинг не нужен. Не используй `--sparkle-local-test` для релиза.
- Сохраняй приватный ключ в своём Keychain, используй отдельный аккаунт `generate_keys` для релизов и резервную копию, не коммить или передавай его в сборку. Для каждого обновления увеличивай `CFBundleVersion`, не меняй bundle ID и публичный ключ без плана ротации, подпиши финальный неизменяемый DMG тем же ключом через `generate_appcast` и проверь `sparkle:edSignature`, размер, build и прямой HTTPS URL. По умолчанию проверяется подпись архива **до** распаковки; сам appcast здесь не подписан.
- Ad hoc — подпись кода для локальной/CI-сборки, а не подпись архива Sparkle и не публичное доверие Gatekeeper. Локальный сценарий с Ed25519 и ad hoc не требует платного сертификата. Для обычного публичного запуска через Gatekeeper нужен отдельный процесс подписи всего вложенного кода и приложения действующей Apple Developer ID Application identity с hardened runtime, нотаризации и stapling. Если меняешь DMG этим процессом, подписывай его для Sparkle после всех изменений. Текущий `build.py` подписывает ad hoc, не использует сертификат Apple и не отправляет на нотаризацию. См. [подписи Sparkle](https://sparkle-project.org/documentation/#3-segue-for-security-concerns).
