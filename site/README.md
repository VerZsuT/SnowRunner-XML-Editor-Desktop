# Сайт GitHub Pages

Статический сайт проекта. Сборки нет: файлы отдаются как есть.

| Файл | Назначение |
|---|---|
| `download.html` | главная страница: первый экран, выбор сборки, возможности, что нового, история версий |
| `ai-agents.html` | страница про MCP и ИИ-агентов: включение, конфигурации клиентов, режим AI, безопасность, FAQ |
| `style.css` | общие стили обеих страниц |
| `icon.svg` | логотип в шапке, на первом экране и favicon; копия `src-tauri/icons/icon.svg` |
| `version-info.json` | последняя версия для автообновления приложения |

Страницы ссылаются друг на друга через общую шапку и подвал; отдельных скриптов сборки
и зависимостей у сайта нет. Ссылки на GitHub Releases прописаны в разметке напрямую,
поэтому страница работает без JavaScript, а ссылку можно открыть в новой вкладке.
Внешних CDN тоже нет: стили и иконка локальные.

## Публикация

Сайт обслуживается GitHub Pages из каталога `site/` (раньше — `docs/`).
В настройках репозитория: **Settings → Pages → Source: Deploy from a branch**,
ветка `main`, каталог `/site`.

Источник нужно переключить с `docs/` на `site/`, иначе старые URL вернут 404.
Через GitHub CLI:

```powershell
gh api --method PUT repos/VerZsuT/SnowRunner-XML-Editor-Desktop/pages `
  -f 'source[branch]=main' -f 'source[path]=/site'
```

Проверка:

```powershell
gh api repos/VerZsuT/SnowRunner-XML-Editor-Desktop/pages
Invoke-WebRequest https://verzsut.github.io/SnowRunner-XML-Editor-Desktop/version-info.json
```

## Автообновление

`version-info.json` имеет вид:

```json
{
  "latestVersion": "1.4.0"
}
```

Сейчас в файле `1.4.0`: после публикации файлов 2.0.0 значение поднимается вместе
со страницей загрузки.

Приложение читает его по адресу
`https://verzsut.github.io/SnowRunner-XML-Editor-Desktop/version-info.json`
и скачивает файлы из GitHub Releases по пути
`v<версия>/SnowRunnerXMLEditor.exe` или `SnowRunnerXMLEditor.zip`.

Порядок:

1. Загрузить оба файла в GitHub Release.
2. Проверить прямые ссылки.
3. Только потом обновить `latestVersion` и страницу загрузки.

Если поднять версию раньше файлов, апдейтер получит 404.

## Правила

* После публикации файлов версия в `download.html` и теге релиза совпадает с `version-info.json`.
  До публикации `version-info.json` остаётся прежним (сейчас `1.4.0`, страница показывает 2.0.0).
* Не добавлять сюда скрипты сборки, зависимости и внешние CDN: Pages отдаёт статику.
* Ссылки на файлы релиза — абсолютные URL GitHub Releases
  (`.../releases/download/<тег>/SnowRunnerXMLEditor.exe`), а не вычисляемые скриптом.
* При выпуске новой версии обновить первый экран, карточки сборок, блок «Что нового»,
  `version-info.json`, а прежнюю текущую версию свернуть в историю с её списком изменений.
* Исторические релизы не удалять: на них ведут старые кнопки. Зеркала на Яндекс Диске
  сохраняются рядом со ссылкой на GitHub.
