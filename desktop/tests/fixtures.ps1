$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "../..")).Path
$out = (New-Item -ItemType Directory -Force (Join-Path $root "local-data/tutor-test")).FullName
& (Join-Path $root ".venv/Scripts/python.exe") (Join-Path $PSScriptRoot "make_sheet.py")
if ($LASTEXITCODE -ne 0) { throw "Could not generate test worksheet" }
Add-Type -AssemblyName System.Speech
$speech = [System.Speech.Synthesis.SpeechSynthesizer]::new()
try {
    $format = [System.Speech.AudioFormat.SpeechAudioFormatInfo]::new(16000,
        [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
    $clips = @(@("zh","zh-CN","小派，这一步为什么要两边同时除以二？"),
               @("en","en-US","Hey Pal, why do we divide both sides by two?"),
               @("quiet","zh-CN","我们今天在书桌旁做一道练习题。"),
               @("follow","zh-CN","我还是不会，你可以写出这一步的结果吗？"))
    foreach ($clip in $clips) {
        $voice = $speech.GetInstalledVoices() | Where-Object { $_.Enabled -and $_.VoiceInfo.Culture.Name -eq $clip[1] } | Select-Object -First 1
        if (-not $voice) { throw ("Missing Windows test voice " + $clip[1]) }
        $speech.SelectVoice($voice.VoiceInfo.Name)
        $speech.SetOutputToWaveFile((Join-Path $out ($clip[0]+".wav")), $format)
        $speech.Speak($clip[2])
        $speech.SetOutputToNull()
    }
} finally { $speech.Dispose() }
