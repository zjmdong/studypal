$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$out = (New-Item -ItemType Directory -Force (Join-Path $root "local-data/tutor-test")).FullName
Add-Type -AssemblyName System.Speech
$speech = [System.Speech.Synthesis.SpeechSynthesizer]::new()
try {
    $format = [System.Speech.AudioFormat.SpeechAudioFormatInfo]::new(16000,
        [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
    $clips = @(@("zh","zh-CN","小派，这一步为什么要两边同时除以二？"),
               @("en","en-US","Hey Pal, why do we divide both sides by two?"),
               @("quiet","zh-CN","我们今天在书桌旁做一道练习题。"),
               @("follow","zh-CN","我还是不会，你可以写出这一步的结果吗？"))
    $practice = @("Hello friend", "Hello friend", "Hello friend", "Hello friend, how do I begin?", "Hello friend")
    for ($i = 0; $i -lt $practice.Count; $i++) {
        $clips += ,@("train-$i", "en-US", $practice[$i])
        $phrase = if ($i -eq 3) { "小派，这一步怎么做？" } else { "小派" }
        $clips += ,@("train-zh-$i", "zh-CN", $phrase)
    }
    foreach ($clip in $clips) {
        $voice = $speech.GetInstalledVoices() | Where-Object { $_.Enabled -and $_.VoiceInfo.Culture.Name -eq $clip[1] } | Select-Object -First 1
        if (-not $voice) { throw ("Missing Windows test voice " + $clip[1]) }
        $speech.SelectVoice($voice.VoiceInfo.Name)
        if ($clip[0] -match '^train-(?:zh-)?(\d)$') {
            $index = [int]$Matches[1]
            $speech.Rate = @(0, -1, 0, 1, 1)[$index]
            $speech.Volume = @(100, 85, 55, 90, 78)[$index]
        }
        $speech.SetOutputToWaveFile((Join-Path $out ($clip[0]+".wav")), $format)
        $speech.Speak($clip[2])
        $speech.SetOutputToNull()
    }
} finally { $speech.Dispose() }
