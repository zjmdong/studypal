param([Parameter(Mandatory)][string]$File)
$player = New-Object System.Media.SoundPlayer (Resolve-Path -LiteralPath $File).Path
try { $player.PlaySync() } finally { $player.Dispose() }
