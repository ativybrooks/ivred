# Writes the made-up values used by examples/live_apps.rs to a temp folder
# and opens them in Notepad, Edge (a text box) and a console window.
#
#   ./tools/live_apps.ps1            # all three
#   ./tools/live_apps.ps1 notepad    # one of notepad, edge, console
param([string]$app = "all")

$dir = Join-Path $env:TEMP "ivred-live-apps"
New-Item -ItemType Directory -Force $dir | Out-Null
$lines = @(
    "Notes for the transfer (made-up data)",
    "",
    "    IBAN: IT60 X054 2811 1010 0000 0123 456",
    "    Mail: mario.rossi.fake@example.com",
    "`tTel: +39 333 123 4567",
    "Card: 4111 1111 1111 1111",
    "        token ghp_a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2a1B2",
    "Server: 192.168.10.20  CF: RSSMRA85T10A562S",
    "Ciao Giulia, scrivi a giulia.ferraresi@example.org per i documenti.",
    "Ricordati di aggiornare il foglio delle spese."
)
$txt = Join-Path $dir "live_fake.txt"
[IO.File]::WriteAllLines($txt, $lines)

$body = [Net.WebUtility]::HtmlEncode(($lines -join "`n"))
$html = @"
<!doctype html><meta charset="utf-8"><title>live_fake page</title>
<style>body{font:16px Segoe UI,sans-serif;margin:24px}
textarea{width:900px;height:260px;font:15px Consolas,monospace}
@media (prefers-color-scheme: dark){body,textarea{background:#202020;color:#e6e6e6}}</style>
<textarea autofocus>$body</textarea>
"@
$page = Join-Path $dir "live_fake.html"
[IO.File]::WriteAllText($page, $html)

if ($app -in "all", "notepad") { Start-Process notepad.exe $txt }
if ($app -in "all", "edge") { Start-Process msedge.exe "--new-window `"$page`"" }
if ($app -in "all", "console") {
    Start-Process conhost.exe "cmd.exe /k title live_fake console & type `"$txt`""
}
