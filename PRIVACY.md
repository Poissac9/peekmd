# Privacy

PeekMD has no account, no analytics and no telemetry. It never sends the text of your files
anywhere. It makes network requests in exactly three situations, each of which can be avoided.

| When | Request | Stored | Turn it off |
|---|---|---|---|
| A Markdown file you open links an image on the web | `GET` of that image URL | `%LOCALAPPDATA%\PeekMD\images` | `remote_images = false` |
| 30 s after start, then every 2 hours | `GET https://api.github.com/repos/Poissac9/peekmd/releases/latest`; if there's a newer version, `GET` of its `peekmd.exe` (Windows) or `PeekMD-macos.zip` (macOS) from GitHub | `%LOCALAPPDATA%\PeekMD\update`, deleted after install | `auto_update = false` |
| You open a link with Ctrl+Shift+O | `GET` of that link; for X posts `GET https://api.fxtwitter.com/i/status/<id>` (also for each post embedded in an Article); for GitHub links the matching `raw.githubusercontent.com` file | a temporary file in `%TEMP%`, deleted after reading | don't use the command |

On Windows all requests go through Windows' own downloader (`URLDownloadToFileW`), with its
default user agent and your system proxy settings; on macOS through the system `curl`. On
macOS, the folders below are all `~/Library/Application Support/PeekMD`. None of them carries an identifier, a cookie set by
PeekMD, or anything about your files beyond the URL itself.

X links are resolved by [FxTwitter](https://github.com/FxEmbed/FxEmbed), a third-party
service. It sees the ID of the post you open.

## On your disk

- `%APPDATA%\PeekMD\settings.toml`: your settings.
- `%LOCALAPPDATA%\PeekMD\session.json`: open tabs, recent files, and per-file view, zoom and
  position. Delete it to forget them.
- `%LOCALAPPDATA%\PeekMD\recovery`: copies of unsaved changes, removed once you save or close.
- `%LOCALAPPDATA%\PeekMD\crash.log`: written if PeekMD crashes. It stays on your machine;
  attach it to an issue yourself if you want to.
