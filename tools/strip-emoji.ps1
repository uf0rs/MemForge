$U = [System.Char]::ConvertFromUtf32
$ru = & $U 0x1F1F7 + (& $U 0x1F1FA)
$gb = & $U 0x1F1EC + (& $U 0x1F1E7)
$fr = & $U 0x1F1EB + (& $U 0x1F1F7)
$warn = & $U 0x26A0
$info = & $U 0x2139
$anchor = & $U 0x2693
$magnifier = & $U 0x1F50D
$coffee = & $U 0x2615
$dev = & $U 0x1F4BB
$tg = & $U 0x1F4E2
$web = & $U 0x1F310
$octopus = & $U 0x1F419
$angle = & $U 0x276F
$refresh = & $U 0x27F3
$le = & $U 0x2264
$ge = & $U 0x2265

$changed = 0
Get-ChildItem -Recurse -Include *.rs,*.md,*.bat | ForEach-Object {
  $text = [IO.File]::ReadAllText($_.FullName)
  $orig = $text
  $text = $text.Replace($ru, 'RU').Replace($gb, 'EN').Replace($fr, 'FR')
  $text = $text.Replace($warn, '!').Replace($info, 'i').Replace($anchor, 'target')
  $text = $text.Replace($magnifier, 'filter').Replace($coffee, '')
  $text = $text.Replace($dev, 'DEV').Replace($tg, 'TG').Replace($web, 'WEB').Replace($octopus, 'GIT')
  $text = $text.Replace($angle, '>').Replace(($refresh + ' '), '')
  $text = $text.Replace($le, '<=').Replace($ge, '>=')
  if ($text -ne $orig) {
    [IO.File]::WriteAllText($_.FullName, $text, (New-Object System.Text.UTF8Encoding $false))
    $changed++
    "patched: $($_.Name)"
  }
}
"files changed: $changed"
