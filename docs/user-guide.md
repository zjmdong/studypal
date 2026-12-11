# StudyPal User Guide

**English** · [简体中文](user-guide.zh-CN.md)

- [Windows installation](#install)
- [macOS installation](#macos-installation)
- [Connect a model service](#connect-a-model-service)
- [Ask in text, with photos or PDFs](#ask-in-text-with-photos-or-pdfs)
- [Study on paper with the camera](#study-on-paper-with-the-camera)
- [Wake words and voice](#wake-words-and-voice)
- [Settings reference](#settings-reference)
- [Privacy and your data](#privacy-and-your-data)
- [Updates](#updates)
- [Troubleshooting](#troubleshooting)
- [Uninstall](#uninstall)

## Install

1. Download `StudyPal_<version>_x64-setup.exe` from the [latest release](https://github.com/zjmdong/studypal/releases/latest).
2. Optional: check the file against the SHA-256 shown in the release notes:
   ```powershell
   Get-FileHash .\StudyPal_0.3.0_x64-setup.exe -Algorithm SHA256
   ```
3. Run the installer. It needs administrator rights and installs to `%ProgramFiles%\StudyPal` for every user on the PC. The camera runtime, vision models and bilingual wake-word models are included, so nothing else needs to be downloaded — except Microsoft Edge WebView2 on the rare PC that doesn't have it yet.

> [!NOTE]
> The installer isn't code-signed. If SmartScreen shows *“Windows protected your PC”*, choose **More info → Run anyway**.

**Upgrading from 0.1.0 or 0.1.1:** quit StudyPal, uninstall it from **Settings → Apps → Installed apps** while leaving *Delete app data* unchecked, then install the new version. From 0.1.2 on, newer installers upgrade in place.

## macOS installation

1. On an Apple Silicon Mac running macOS 13 or newer, download **`StudyPal_x.y.z_aarch64.dmg`** from [Releases](https://github.com/zjmdong/studypal/releases/latest). You can verify it with `shasum -a 256 *.dmg` against the SHA-256 listed on the release page.
2. Open the DMG and, as the window shows, drag **StudyPal** onto the **Applications** folder, eject the DMG, then open StudyPal from Applications. The app uses an ad-hoc signature and is distributed without Apple notarization.
3. If Gatekeeper blocks the first launch on macOS 15 or later, try opening the app once, then choose **System Settings → Privacy & Security → Open Anyway**. On macOS 13 and 14, Control-click StudyPal in Applications and choose **Open**, then confirm. [Apple’s Gatekeeper guide](https://support.apple.com/en-us/102445)
4. If macOS reports that the app is damaged, download it again and check the DMG checksum. For a verified copy from this project, you can remove its quarantine attribute in Terminal:

   ```sh
   xattr -dr com.apple.quarantine /Applications/StudyPal.app
   ```

5. Start a session and allow camera and microphone access. To change a denial, open **System Settings → Privacy & Security → Camera** or **Microphone**, enable StudyPal, then quit and reopen it. Select a device under **StudyPal Settings → General**. A USB webcam works directly. For Continuity Camera, keep a compatible iPhone with iOS 16+ nearby, signed in to the same Apple Account, with Wi-Fi, Bluetooth and Continuity Camera enabled. Choose your iPhone or **Desk View** if supported. [Apple’s Continuity Camera guide](https://support.apple.com/en-us/102546)

StudyPal stores service keys in your login Keychain. In-app updates verify the signed Mac archive, replace the application and reopen it automatically. Because StudyPal uses an ad-hoc signature, macOS treats each update as a new app and asks once more for camera, microphone and Keychain access. StudyPal asks for all of these one after another when it starts, camera and microphone first and the Keychain last, so nothing pops up mid-session: choose **Allow** for the camera and microphone and **Always Allow** for the Keychain. After that, the Keychain does not ask again until the next update or reinstall. A version installed through an in-app update does not need **Open Anyway** again; that is only needed after downloading a new DMG from the web.

## Connect a model service

StudyPal uses three cloud services you control:

| Service | What it does | Default |
| --- | --- | --- |
| **Chat model** | Reads your question and the page images, writes the answer | DeepSeek, `https://api.deepseek.com` |
| **Speech recognition (ASR)** | Turns your spoken question into text | DeepSeek speech tools — or Zhipu, SiliconFlow, Alibaba Cloud Bailian, Volcano Engine / Doubao |
| **Speech synthesis (TTS)** | Reads the answer aloud | DeepSeek speech tools — or any of the providers above |

### Use DeepSeek (quickest)

Open **Settings → API**, paste your key into **API Key** for the chat model and click **Save**. Alternatively set a Windows *user* environment variable named `DEEPSEEK_API_KEY` and restart StudyPal.

### Choose speech providers

In **Settings → API**, pick a provider separately for **Speech recognition** and **Speech synthesis**. Choosing a provider fills in its URL and default model; add that provider's key and click **Test connection** (recognition uploads a built-in clip, synthesis says a short phrase). **Settings → Voice** previews the voices of the selected synthesis service.

| Provider | Default ASR model | Default TTS model / voice | Notes |
| --- | --- | --- | --- |
| DeepSeek | built-in ASR | built-in TTS / stella | DeepSeek API key. [ASR](https://api-docs.deepseek.com/guides/asr/) · [TTS](https://api-docs.deepseek.com/guides/tts/) |
| Zhipu | glm-asr-2512 | glm-tts / tongtong | Zhipu Open Platform API key. [ASR](https://docs.bigmodel.cn/cn/guide/models/sound-and-video/glm-asr-2512) · [TTS](https://docs.bigmodel.cn/api-reference/模型-api/文本转语音) |
| SiliconFlow | FunAudioLLM/SenseVoiceSmall | FunAudioLLM/CosyVoice2-0.5B / alex | SiliconFlow China key. For a custom system voice enter the full `model:voice` name. [ASR](https://docs.siliconflow.cn/docs/api/audio-transcriptions-post) · [TTS](https://docs.siliconflow.cn/docs/api/audio-speech-post) |
| Alibaba Cloud Bailian | qwen3-asr-flash | qwen3-tts-flash / Cherry | Beijing region by default; a workspace-specific URL can be entered manually. [ASR](https://help.aliyun.com/zh/model-studio/qwen-asr-api-reference) · [TTS](https://help.aliyun.com/zh/model-studio/qwen-tts-api) |
| Volcano Engine / Doubao | volc.bigasr.auc_turbo | doubao-seed-tts-3.0 / 团子 | New-style API key from the Doubao **speech** console, with fast file recognition and the chosen 3.0 voice enabled. Enter the resource ID as the ASR model. [ASR](https://docs.volcengine.com/docs/doubao-voice/large-model-recording-file-lite-recognition-api?lang=zh) · [TTS](https://docs.volcengine.com/docs/doubao-voice/seed-tts-3-0-http-streaming?lang=zh) |

### Use another provider or a local server

For each service you can set a **Request URL** (a full endpoint or a base URL), a **Model name** and an **API key**. Any OpenAI-compatible API works:

- chat → `…/chat/completions`
- ASR → `…/audio/transcriptions`
- TTS → `…/audio/speech`

A custom speech-recognition service must accept a multipart WAV upload and return JSON with a `text` field. A custom speech-synthesis service must accept `input`, `model`, `voice` and `response_format` and return raw 24 kHz mono 16-bit little-endian PCM; playback starts as soon as the first audio arrives.

Remote services must use **HTTPS**. Plain HTTP is accepted only for `localhost`, `127.0.0.1` and `[::1]`, which makes self-hosted models easy to try. URLs can't contain credentials, query strings or fragments. Use **Test connection** to check a service before saving.

Keys are stored per service and per server origin in **Windows Credential Manager** or the **macOS login Keychain** for your user account — never in plain-text files. Clearing the field and saving removes the stored key.

## Ask in text, with photos or PDFs

- Type into **Message StudyPal** and press Enter.
- Click **+** (or drag files onto the window) to attach images or PDFs. Every page of a PDF is converted into an image the tutor can read.
- Answers appear as they are written. When the content calls for it they use headings, bold, highlights, lists and tables, and formulas are rendered with KaTeX. Long formulas shrink to fit; only a very wide table scrolls sideways.
- While StudyPal answers, the send button becomes **Stop answering**. Click it to end the answer and its speech, then ask again.
- The three chips on the start screen — **Try an example**, **Find a starting point** and **Practice another** — load a sample worksheet so you can see how it works without a camera.
- Turn on **Settings → Voice → Read text replies aloud** if you'd like typed answers spoken too.
- Your conversations appear in the sidebar (☰) so you can return to them later.

## Study on paper with the camera

1. Click the **camera icon** in the input box. The paper view opens on the left and the conversation on the right.
2. Place your worksheet under the camera. When the sheet is found you'll see its outline. Mount the camera above the desk looking down; about 0.6–0.7 m above the paper works well for a 1080p webcam.
3. **Point and ask.** Hold your index finger still on a spot for **1.5 seconds**. A ring fills around your fingertip, turns green and you hear a chime — now just ask your question, e.g. *“Why can these cancel?”*.
4. **Or use a wake word.** Say *“小派，这一步怎么来的？”* or *“Hey Pal, why is this step true?”*.
5. When you stop talking, StudyPal stops listening and transcribes your question. Pausing to think, taking a breath or speaking slowly won't cut you off. To finish sooner, click the **×** next to the waveform; what you have said so far is transcribed.
6. To ask a follow-up right after an answer without pointing or saying the wake word again, turn on **Listen for a follow-up after each reply** in **Settings → Voice** (off by default).

The full page and the fingertip crop are attached above your question in the conversation, so you can always see what the tutor looked at.

**Controls under the paper view**

| Button | Action |
| --- | --- |
| 📷 Camera | Turn the camera on/off for this session |
| 🎙️ Microphone | Turn the microphone on/off |
| ✋ Gesture | Enable/disable point-to-ask (a slashed hand means off) |
| 🔊 Speaker | Read answers aloud or keep them silent |
| **End session** | Stop the camera and microphone |

No camera yet? Click **View sample page** in the empty paper view to try the flow with a built-in worksheet.

**Camera orientation and resolution.** Place the paper at any angle and mount the camera any way round: StudyPal flattens the page and turns it upright by its text. On a page with little text it follows the previous page or your hand. The camera opens at 1080p. If yours is sharper, pick a higher mode under **Settings → General → Resolution**. The actual resolution and frame rate are shown above the live view.

**Picture quality.** These options are in **Settings → General**:

| Option | What it does |
|---|---|
| **Camera view** | *Detect the page* finds, flattens and turns the sheet. If it struggles on your desk, choose *Whole picture*: StudyPal looks for your finger in the full view and sends the whole picture. Set **Rotate picture** if it is sideways or upside down. |
| **Page image** | How the page is cleaned up before it is sent to the model. *Original* (default) only flattens and turns the page. *Enhanced* evens out the light, removes shadows, darkens faint writing and sharpens small writing while keeping colours. *Black and white* looks like a scan and may lose pale pencil and colours; use it only for pages of plain text. |
| **Adjust exposure** (Windows) | Darkens the camera when white paper looks washed out. Turn it off if you see flickering stripes. |

> [!TIP]
> If small writing such as exponents and subscripts is hard to read in the picture, the model may misread it too. Move the camera closer so the sheet fills more of the view, or pick a higher resolution. Together with *Enhanced*, thin strokes become much clearer.

## Wake words and voice

The built-in wake words are **小派** (Chinese) and **Hey Pal** (English). They're detected offline by an on-device keyword-spotting model.

**Add your own wake word.** In **Settings → Voice**, enter a Chinese or English phrase under *Custom wake word*. While it is set, only your custom word wakes StudyPal and the two built-in words are greyed out; clear the field to bring them back. The built-in words are shown for reference and cannot be edited. After you save a new custom word, StudyPal offers to train it.

**Train a wake word.** Click **Start training** and pick one of the active wake words. The training page listens automatically — say the phrase five times as prompted. After the fifth sample passes verification you return to Voice settings; click **Save** to apply it. Training is stored on this PC per wake word and per microphone, and the recordings are discarded after verification. Once trained, Voice settings lists *Trained wake words* and the button becomes **Retrain wake words**: after you confirm, it clears all training, restores the defaults and starts training again.

**Reading aloud.** Answers are spoken while they are still being written. Fractions, roots, powers and subscripts, derivatives, integrals, vectors, units and chemical equations in maths, physics and chemistry are read the way a teacher would say them, in Chinese or English. Voice wake pauses while StudyPal speaks, so its own voice can't wake it; to interrupt, click the stop button.

**Ask for a reading or dictation.** Ask StudyPal to read something to you, e.g. *“Read this sentence, then explain the grammar”* or *“Dictate these words”*. It reads the text, then goes on to speak the explanation. Speech must be on (the speaker button in a live session, or **Read text replies aloud** for typed questions). This currently needs a DeepSeek chat model, and reading slowly works only with SiliconFlow or a custom OpenAI-compatible speech service.

**Voice.** Pick a voice (*Service default*, *Stella*, *Tide*, or a custom voice ID for compatible services), a tone (*Natural*, *Lively*, *Calm*), speed and volume. Click **Preview voice** to hear it.

## Settings reference

| Page | Options |
| --- | --- |
| **General** | Interface language (简体中文 / English), default camera and microphone, appearance (system / light / dark), motion (system / reduced), local nickname |
| **Conversation** | *My learning preferences* (e.g. “I'm in grade 8, explain in short steps”), tutor profiles, and the system prompt — you can view the full prompt sent to the model. The default **Pal tutor** picks a style for each question: a hint, finding the mistake, the answer to the part you point at, an explanation, or a review. **Hints only**, **Find mistakes only**, **Give the answer** (only the part you point at), **Teach** and **Review** keep to one style. Every profile can be edited or deleted (at least one stays) |
| **Voice** | Wake words, custom wake word and training, voice, tone, speed, volume, read text replies aloud |
| **API** | Request URL, model and key for the chat, ASR and TTS services; test connection |
| **Software updates** | Automatic checks, preferred download source and manual update checks |
| **About** | Version information, and **Export diagnostic log** |

## Privacy and your data

- **Camera and microphone are processed on your PC.** Paper detection, hand tracking, wake words and end-of-speech detection all run locally.
- **What leaves your PC:** when you ask a question, StudyPal sends the question audio or text, the relevant page image and fingertip crop, your attachments, recent conversation turns and your tutor settings to the services *you* configured. Nothing is sent to the StudyPal authors.
- **Stored locally:** API keys are kept in Windows Credential Manager or the macOS Keychain. Everything else is in these folders:

  | What | Windows | macOS |
  | --- | --- | --- |
  | Conversations and attachments | `%APPDATA%\com.studypal.tutor` | `~/Library/Application Support/com.studypal.tutor` |
  | Preferences | `%LOCALAPPDATA%\com.studypal.tutor` | `~/Library/WebKit/com.studypal.tutor` |

  Conversations are not encrypted: anyone who can use your computer account can read them.
- **Upgrading from 0.2.0 or earlier:** your conversations are imported automatically the first time you open 0.3.0. The old copy stays in the preferences folder for now so you can go back to 0.2.0, so deleting an imported conversation does not remove it from that copy.
- Wake-word training recordings are released right after verification.

Check the privacy policy of the model provider you choose, especially if StudyPal is used by children.

## Updates

Open **Settings → Software updates** to see your version, choose a source, or check now. Automatic checks run about ten seconds after startup, at most once every 24 hours. StudyPal waits until a live session ends before showing the release notes. Choose **Update now**, **Later**, or **Skip this version**. A manual check lets you revisit a skipped version.

The download shows its source and progress. You can cancel it or let StudyPal retry the other source if a download or signature check fails. After verification, choose **Install and restart** (on Windows, approve the administrator prompt; on macOS, the app replaces itself and reopens automatically).

If you have 0.1.10 or earlier, manually download and install [0.1.11](https://github.com/zjmdong/studypal/releases/tag/v0.1.11) once. StudyPal will then check for future updates in the app.

## Troubleshooting

| Problem | What to try |
| --- | --- |
| *“Please configure a DeepSeek API key”* | Add a key in **Settings → API** or set `DEEPSEEK_API_KEY`, then restart |
| Remote service rejected | Make sure the URL starts with `https://` (only localhost may use `http://`) |
| Camera stays black | Close other apps using the camera, pick it explicitly in **Settings → General**, and check *Windows Settings → Privacy → Camera* or *macOS System Settings → Privacy & Security → Camera* |
| Paper isn't detected | Keep most of the sheet in view and avoid strong glare. With several sheets, point at the one you mean. Otherwise choose **Settings → General → Camera view → Whole picture** |
| Fingertip ring doesn't appear | Make sure the gesture button isn't slashed; point with one finger and keep it still |
| Earlier conversations are missing after upgrading to 0.3.0 | Quit and reopen StudyPal to import them again. If they are still missing, do not delete app data; export the diagnostic log and open an issue |
| StudyPal doesn't read a passage when asked | Turn speech on, and use a DeepSeek chat model |
| Wake word triggers poorly | Run wake-word training for your microphone, and speak at a normal distance |
| No sound | Check the speaker button in the session and the volume in **Settings → Voice** |
| Small writing is blurry in the page picture | Move the camera closer or pick a higher mode in **Settings → General → Resolution**, and set **Page image** to *Enhanced* |
| *“The answer was too long and got cut off”* | What was shown is kept. Ask StudyPal to continue, or split the question into smaller ones |
| Installer blocked | SmartScreen → **More info → Run anyway** |

Still stuck? [Open an issue](https://github.com/zjmdong/studypal/issues/new/choose) with your operating system version, StudyPal version and the steps to reproduce. Never include API keys or private photos.

To help the developer find the cause, choose **Settings → About → Export diagnostic log**. StudyPal saves a zip file in your Downloads folder and shows it in File Explorer or Finder; attach it to the issue. The log records only what each part of StudyPal did since it started (camera, microphone, wake word, cloud response times, updates and errors) and its CPU and memory use. It never contains your conversations, photos, recordings, wake words, names, service addresses or keys.

## Uninstall

Uninstall StudyPal from **Windows Settings → Apps → Installed apps**. Tick *Delete app data* to also remove conversations and settings. Stored keys can be removed in **Credential Manager → Windows Credentials** (entries start with `StudyPal/`).

On macOS, quit StudyPal and move it from Applications to the Trash. Remove individual saved keys from Settings before uninstalling, or use Keychain Access. Conversations and settings stay in the folders listed under [Privacy and your data](#privacy-and-your-data); delete those folders to remove them.
