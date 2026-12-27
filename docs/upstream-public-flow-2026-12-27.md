# Upstream public-flow review

This note records the read-only review of the public implementations used by the
live adapters. The review was performed on December 27, 2026 in an isolated
worktree. No browser storage, environment-variable values, cookies, tokens, or
other credentials were read.

## Bilibili Manga

`lanyeeee/bilibili-manga-download-script` runs inside an already authorized
Bilibili manga page. It hooks the page's existing XHR calls for `GetEpisode`,
`GetImageIndex`, `ImageToken`, and `GetEpisodeBuyInfo`. It removes the format
suffix from the `ImageToken` URL payload so the response supplies the original
image `complete_url`. The script contains no public token or signature
derivation, alternate API host, or alternate image host.

`lanyeeee/bilibili-manga-downloader` makes the same Twirp sequence directly.
`ComicDetail` obtains the work and episode list, `GetImageIndex` obtains image
paths, and `ImageToken` returns the signed image URL. The client sends browser
style JSON headers, `device=pc`, `platform=web`, referer, origin, and an
explicit Cookie. Business code 99 is reported by the upstream client as an
incomplete Cookie and requires the user to refresh the browser session and
provide the complete value. Its QR-code login endpoints create a user login
session, so this project leaves them out of unattended live mode. Its update
check only reads GitHub Releases and supplies no API authorization material.

The adapter therefore keeps `XXX_COMIC_BILIBILI_COOKIE` as an explicit
configuration prerequisite for protected work and does not claim a public
signature/token path.

## CopyManga

`lanyeeee/copymanga-downloader` uses the API v3 sequence `comic2`, paginated
`comic/{work}/group/{group}/chapters`, and `chapter2`. Its default API host is
`api.copy202601.com`. It sends the public client headers `COPY/3.0.0`,
`version=2025.08.15`, `platform=1`, `webp=1`, and `region=1`. `chapter2` sends
`Authorization: Token <token>` and returns HTTP 210 for risk control. The
upstream account pool can register and log in generated accounts, which is an
account-authorized flow and is not used here. The upstream source exposes a
custom API-domain setting, but no public token derivation or alternate image
signature. Page image URLs are consumed from the authorized response.

The adapter therefore keeps `XXX_COMIC_COPYMANGA_TOKEN` explicit for
`chapter2`, and `XXX_COMIC_COPYMANGA_API_HOST` and
`XXX_COMIC_COPYMANGA_IMAGE_HOST` remain optional host overrides. HTTP 210 is
reported as blocked and is never rewritten as success.

## Manhuagui

`lanyeeee/manhuagui-downloader` requests the public work HTML and selected
chapter HTML from `www.manhuagui.com`. It unpacks `__VIEWSTATE` with
LZ-String, expands the packed chapter dictionary, validates the decoded
identity and page count, then constructs image URLs on `i.hamreus.com`.
The decoded `sl.e` and `sl.m` fields are expiring query parameters and must be
forwarded to every image URL. Image requests use the Manhuagui referer.

The reviewed upstream source contains no alternate official API host and no
alternate image domain. Its login and user-shelf operations use an explicit
Cookie, but public work and chapter parsing do not require one. The adapter
therefore uses the upstream `www.manhuagui.com` and `i.hamreus.com` flow and
does not invent a fallback domain.

## Real public-network check

The following command was run with the CLI built in `/tmp`:

```text
python3 scripts/live-check.py /tmp/xxx-7118-target/debug/xxx-comic-cli manhuagui https://www.manhuagui.com/comic/12345/ --pages 2
```

The report is `/tmp/xxx-comic-manhuagui-nivkoeio/report.json`. Discovery,
info, chapters, and download all returned `status=blocked` after four request
attempts with `request timed out`. Verification and CBZ, EPUB, and PDF export
were correctly skipped because no manifest was produced. Independent public
requests to `www.manhuagui.com`, `manhuagui.com`, and `i.hamreus.com` also
timed out after ten seconds each, so this run provides no evidence of a
successful image download and is not marked successful.

