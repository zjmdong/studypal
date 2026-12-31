# StudyPal User Guide

**English** · [简体中文](user-guide.zh-CN.md)

- [Windows installation](#install)
- [macOS installation](#macos-installation)
- [Connect a model service](#connect-a-model-service)
- [Ask in text, with photos or PDFs](#ask-in-text-with-photos-or-pdfs)
- [Models and thinking](#models-and-thinking)
- [Projects and files](#projects-and-files)
- [Memory](#memory)
- [Long chats and usage](#long-chats-and-usage)
- [Study on paper with the camera](#study-on-paper-with-the-camera)
- [Wake words and voice](#wake-words-and-voice)
- [Settings reference](#settings-reference)
- [Privacy and your data](#privacy-and-your-data)
- [Updates](#updates)
- [Troubleshooting](#troubleshooting)
- [Uninstall](#uninstall)
- [Known issues](#known-issues)

## Install

1. Download `StudyPal_<version>_x64-setup.exe` from the [latest release](https://github.com/zjmdong/studypal/releases/latest).
2. Optional: check the file against the SHA-256 shown in the release notes:
   ```powershell
   Get-FileHash .\StudyPal_0.4.0_x64-setup.exe -Algorithm SHA256
   ```
3. Run the installer. It needs administrator rights and installs to `%ProgramFiles%\StudyPal` for every user on the PC. The camera runtime, vision models and bilingual wake-word models are included, so nothing else needs to be downloaded.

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

Open **Settings → API services**, paste your key into **API Key** for the chat model. Settings save themselves. Alternatively set a Windows *user* environment variable named `DEEPSEEK_API_KEY` and restart StudyPal.

### Use an OpenCode Go subscription

[OpenCode Go](https://opencode.ai/docs/go/) is one subscription covering many models. To use it for chat:

1. Open **Settings → API services**, choose **Chat model** as the service and **OpenCode Go** as the **Model provider**.
2. Choose a model from the **Model** menu. The list is fetched from OpenCode; the button beside it refreshes it. Models marked *Text only* can't see images, so they can't be used in a live session.
3. Enter your OpenCode API key and click **Test connection**.

You can also switch models under the message box. Models differ in their thinking levels, so the slider shows only the ones a model supports. A few always think a little; their lowest level reads *Minimal thinking*.

OpenCode Go has no speech recognition or speech synthesis, so keep another provider for those. Models that train on your chats are left out of the list.

### Choose speech providers

In **Settings → API services**, pick a provider separately for **Speech recognition** and **Speech synthesis**. Choosing a provider fills in its URL and default model; add that provider's key and click **Test connection** (recognition uploads a built-in clip, synthesis says a short phrase). **Settings → Voice & audio** previews the voices of the selected synthesis service.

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

Keys are stored per service and per server origin in **Windows Credential Manager** or the **macOS login Keychain** for your user account — never in plain-text files. Clearing the field removes the stored key.

## Ask in text, with photos or PDFs

- Type into **Message Pal** and press Enter.
- Click **+** (or drag files onto the window) to attach images, PDFs (up to 20 MB) or text files. For a PDF, the tutor reads the pages it needs, so a whole handout or textbook works; you can also name a page, e.g. *“page 57, question 2”*.
- Answers appear as they are written. When the content calls for it they use headings, bold, highlights, lists and tables, and formulas are rendered with KaTeX. Long formulas shrink to fit; only a very wide table scrolls sideways.
- While StudyPal answers, the send button becomes **Stop answering**. Click it to end the answer and its speech, then ask again.
- The three chips on the start screen — **Try an example**, **Find a starting point** and **Practice another** — load a sample worksheet so you can see how it works without a camera.
- Turn on **Settings → Voice & audio → Read text chat replies aloud** if you'd like typed answers spoken too.
- Your conversations appear in the sidebar, where you can search them and return to them later. Each chat remembers its own history.

## Models and thinking

The button under the message box shows the chat model and its thinking level, e.g. **DeepSeek Flash · Thinking off**. Click it to:

- **Set the thinking level.** Drag the slider: *Off* answers straight away and is fastest; *Low*, *High* and *Max* think first, longer each time. Use a higher level for hard questions. The choice is saved for this chat and used for the next new one. Models without thinking control show the slider locked.
- **Choose a model.** Click the model name to see what the configured service offers. Models marked *Text only* can't see images, so they can't be used in a live session.

While it thinks, StudyPal shows **Thinking**; the finished step reads *Thought for 4s*. Click it to read the thinking. When the tutor uses a tool, each step is shown as it runs, such as *Read Handout.pdf, page 57*, *Look back through the chat* or *Look in memory*. Click a step to see what it looked for, the result and how long it took. A step that didn't work shows the reason; the answer goes on without it. More than three steps fold into one line.

With thinking on, replies in a live session are noticeably slower. StudyPal tells you the first time and lets you turn it off.

## Projects and files

The sidebar has a search field, the **Memory** and **Files** pages, and your chats grouped by **project**. The button at the top left hides it.

- **Projects.** Click **+** next to *Projects* to make one, e.g. one per subject. Every chat belongs to a project; new chats go to *Default project*. Use **⋯** on a project to start a new chat in it, rename it or archive it. Archived projects and their chats are kept and can be restored from *Archived projects*.
- **Moving chats.** Drag a chat onto a project, or choose **⋯ → Move to a project…**. A toast lets you undo the move.
- **Files.** The Files page lists every image, PDF and text file from your chats, and the desk photos taken in live sessions. Filter by type or project, search by name, open a file, or jump to the chat it came from. Desk photos can be deleted; the chat stays and shows *Attachment deleted* in their place.
- **Storage.** **Settings → Storage** sets how much space files may use (2–50 GB, 10 GB by default). You'll get a reminder at 90%. When it's full you're asked to clean up: desk photos first, then files not used for 7 days. You see the list before anything is deleted. Chat text and memory are never deleted this way.

## Memory

StudyPal remembers things about you across chats and uses them in later lessons: where you get stuck, what you're good at, how you like to learn, study habits, goals, coming events such as tests, and a few basics about you.

- **Tell it directly.** Say or type *“Remember that I like a picture before the formula”* or *“请记住，周三晚上有英语听力”*. Pal saves it and tells you what it saved. To change something, just say the new version, e.g. *“Remember, the maths test moved to Friday”*; the old note is replaced and kept as history. To remove one, say *“Forget that …”*.
- **It also notes things itself.** After each reply, StudyPal looks for anything worth keeping and saves it in the background.
- **It knows today's date.** Pal can answer *“What do I have on Wednesday evening?”* or *“What's on tomorrow?”* from your notes, counting by your computer's date and time.
- **The Memory page.** Open **Memory** in the sidebar to see every note, grouped by kind, with where it came from. Pin a note so it is always used, edit it (1–120 characters), or delete it. Search notes or show one project's. Use **⋯** to export them as Markdown or JSON (saved to Downloads) or clear all. The switch at the top turns memory off: the notes are kept, but Pal won't use them or add new ones.
- **The memory model.** The first time memory is used, StudyPal downloads a small search model (about 135 MB) that runs on your computer. Memory works during the download, just less precisely. If it fails, check your network and disk space and click **Download failed. Retry**.

Memory never replaces the Memory page: if Pal's reply and the page disagree, the page is right.

## Long chats and usage

Pal rereads the whole chat before every reply. The bar next to the usage numbers shows how full that context is; click it to see what takes the space (earlier messages, memory, tutoring rules, the current page and question).

- **Tidying up.** At 70%, StudyPal turns the older part of the chat into a summary in the background, so you can keep going in the same chat. The original messages stay; scroll up to read them. A line in the chat shows when this happens.
- **Looking back.** When a question refers to something earlier in a long chat, Pal can look back through the original turns.
- **Usage.** Below the message box StudyPal shows the tokens used in this chat and, for DeepSeek, an estimated cost. Click it for this turn and the whole chat. The cost is an estimate; your provider's bill is what counts. Services that don't report usage show *No usage data*.

## Study on paper with the camera

1. Click the **camera icon** in the input box. The paper view opens on the left and the conversation on the right.
2. Place your worksheet under the camera. When the sheet is found you'll see its outline. Mount the camera above the desk looking down; about 0.6–0.7 m above the paper works well for a 1080p webcam.
3. **Point and ask.** Hold your index finger still on a spot for **1.5 seconds**. A ring fills around your fingertip, turns green and you hear a chime — now just ask your question, e.g. *“Why can these cancel?”*.
4. **Or use a wake word.** Say *“小派，这一步怎么来的？”* or *“Hey Pal, why is this step true?”*.
5. When you stop talking, StudyPal stops listening and transcribes your question. Pausing to think, taking a breath or speaking slowly won't cut you off. To finish sooner, click the **×** next to the waveform; what you have said so far is transcribed.
6. To ask a follow-up right after an answer without pointing or saying the wake word again, turn on **Listen for a follow-up after each reply** in **Settings → Voice & audio** (off by default).

The full page and the fingertip crop are attached above your question in the conversation, so you can always see what the tutor looked at.

**Controls under the paper view**

| Button | Action |
| --- | --- |
| 📷 Camera | Turn the camera on/off for this session |
| 🎙️ Microphone | Turn the microphone on/off |
| ✋ Gesture | Enable/disable point-to-ask (a slashed hand means off) |
| 🔊 Speaker | Read answers aloud or keep them silent |
| **End session** | Stop the camera and microphone |

No camera yet? Click **Show sample worksheet** in the empty paper view to try the flow with a built-in worksheet.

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

**Add your own wake word.** In **Settings → Voice & audio**, enter a Chinese or English phrase under *Custom wake word*. While it is set, only your custom word wakes StudyPal and the two built-in words are greyed out; clear the field to bring them back. The built-in words are shown for reference and cannot be edited. After you enter a new custom word, StudyPal offers to train it.

**Train a wake word.** Click **Start training** and pick one of the active wake words. The training page listens automatically — say the phrase five times as prompted. After the fifth sample passes verification you return to the voice settings and the training applies. Training is stored on this PC per wake word and per microphone, and the recordings are discarded after verification. Once trained, Voice settings lists *Trained wake words* and the button becomes **Retrain wake words**: after you confirm, it clears all training, restores the defaults and starts training again.

**Reading aloud.** Answers are spoken while they are still being written. Fractions, roots, powers and subscripts, derivatives, integrals, vectors, units and chemical equations in maths, physics and chemistry are read the way a teacher would say them, in Chinese or English. Voice wake pauses while StudyPal speaks, so its own voice can't wake it; to interrupt, click the stop button.

**Ask for a reading or dictation.** Ask StudyPal to read something to you, e.g. *“Read this sentence, then explain the grammar”* or *“Dictate these words”*. It reads the text, then goes on to speak the explanation. Speech must be on (the speaker button in a live session, or **Read text chat replies aloud** for typed questions). This currently needs a chat model from DeepSeek or OpenCode Go, and reading slowly works only with SiliconFlow or a custom OpenAI-compatible speech service.

**Voice.** Pick a voice (*Service default*, *Stella*, *Tide*, or a custom voice ID for compatible services), a tone (*Natural*, *Lively*, *Calm*), speed and volume. Click **Preview voice** to hear it.

## Settings reference

Settings save themselves; there is no save button.

| Page | Options |
| --- | --- |
| **General** | Interface language (简体中文 / English), default camera and microphone, appearance (system / light / dark), motion (system / reduced), local nickname |
| **Chat** | *My learning preferences* (e.g. “I'm in grade 8, explain in short steps”), tutor profiles, and the system prompt — you can view the full prompt sent to the model. The default **Pal tutor** picks a style for each question: a hint, finding the mistake, the answer to the part you point at, an explanation, or a review. **Hints only**, **Find mistakes only**, **Give the answer** (only the part you point at), **Teach** and **Review** keep to one style. Every profile can be edited or deleted (at least one stays) |
| **Voice & audio** | Wake words, custom wake word and training, voice, tone, speed, volume, read text replies aloud |
| **API services** | Request URL, model and key for the chat, ASR and TTS services; test connection |
| **Storage** | How much space files and desk photos may use, and cleaning up old files |
| **Software updates** | Automatic checks, preferred download source and manual update checks |
| **About** | Version information, and **Export diagnostic log** |

**Keyboard shortcuts**

| Action | macOS | Windows |
| --- | --- | --- |
| New chat | `⌘N` | `Ctrl+N` |
| Stop answering | `⌘.` | `Ctrl+.` |
| Current chat / Memory / Files | `⌘1` / `⌘2` / `⌘3` | `Ctrl+1` / `Ctrl+2` / `Ctrl+3` |
| Settings | `⌘,` | `Ctrl+,` |

## Privacy and your data

- **Camera and microphone are processed on your PC.** Paper detection, hand tracking, wake words and end-of-speech detection all run locally.
- **What leaves your PC:** when you ask a question, StudyPal sends the question audio or text, the relevant page image and fingertip crop, the pages of your attachments it reads, the conversation (or a summary of its older part), your memory notes and your tutor settings to the services *you* configured. After a reply, the turn is sent once more so the model can pick out anything worth remembering. Nothing is sent to the StudyPal authors.
- **Stored locally:** API keys are kept in Windows Credential Manager or the macOS Keychain. Everything else is in these folders:

  | What | Windows | macOS |
  | --- | --- | --- |
  | Conversations, attachments and memory | `%APPDATA%\com.studypal.tutor` | `~/Library/Application Support/com.studypal.tutor` |
  | Preferences | `%APPDATA%\com.studypal.tutor\interface.json` | `~/Library/Preferences/com.studypal.tutor.plist` |

  Conversations and memory are not encrypted: anyone who can use your computer account can read them.
- **Upgrading from 0.2.0 or earlier:** your conversations are imported automatically the first time you open 0.3.0 or later. Settings of versions before 0.4.0 are taken over the same way. The old copy stays in `%LOCALAPPDATA%\com.studypal.tutor` or `~/Library/WebKit/com.studypal.tutor`, so deleting an imported conversation does not remove it from that copy.
- Wake-word training recordings are released right after verification.
- The memory search model is downloaded from Hugging Face (or its mirror) and runs on your computer. No student text is sent to download it.

Check the privacy policy of the model provider you choose, especially if StudyPal is used by children.

## Updates

Open **Settings → Software updates** to see your version, choose a source, or check now. Automatic checks run about ten seconds after startup, at most once every 24 hours. StudyPal waits until a live session ends before showing the release notes. Choose **Update now**, **Later**, or **Skip this version**. A manual check lets you revisit a skipped version.

The download shows its source and progress. You can cancel it or let StudyPal retry the other source if a download or signature check fails. After verification, choose **Install and restart** (on Windows, approve the administrator prompt; on macOS, the app replaces itself and reopens automatically).

If you have 0.1.10 or earlier, manually download and install [0.1.11](https://github.com/zjmdong/studypal/releases/tag/v0.1.11) once. StudyPal will then check for future updates in the app.

## Troubleshooting

| Problem | What to try |
| --- | --- |
| *“Please configure a DeepSeek API key”* | Add a key in **Settings → API services** or set `DEEPSEEK_API_KEY`, then restart |
| Remote service rejected | Make sure the URL starts with `https://` (only localhost may use `http://`) |
| Camera stays black | Close other apps using the camera, pick it explicitly in **Settings → General**, and check *Windows Settings → Privacy → Camera* or *macOS System Settings → Privacy & Security → Camera* |
| Paper isn't detected | Keep most of the sheet in view and avoid strong glare. With several sheets, point at the one you mean. Otherwise choose **Settings → General → Camera view → Whole picture** |
| Fingertip ring doesn't appear | Make sure the gesture button isn't slashed; point with one finger and keep it still |
| Earlier conversations are missing after upgrading to 0.3.0 | Quit and reopen StudyPal to import them again. If they are still missing, do not delete app data; export the diagnostic log and open an issue |
| StudyPal doesn't read a passage when asked | Turn speech on, and use a chat model from DeepSeek or OpenCode Go |
| Wake word triggers poorly | Run wake-word training for your microphone, and speak at a normal distance |
| No sound | Check the speaker button in the session and the volume in **Settings → Voice & audio** |
| Small writing is blurry in the page picture | Move the camera closer or pick a higher mode in **Settings → General → Resolution**, and set **Page image** to *Enhanced* |
| *“The answer was too long and got cut off”* | What was shown is kept. Ask StudyPal to continue, or split the question into smaller ones |
| *“The memory model couldn’t be downloaded or verified”* | Check your network and disk space, then click **Download failed. Retry** on the Memory page. Memory still works meanwhile, less precisely |
| A model can't be chosen for a live session | It is *Text only* and can't see images. Choose another model |
| *“Storage is full”* | Clean up in **Settings → Storage**, delete files on the Files page, or raise the limit. Your text is still saved |
| Pal's answer about a note doesn't match the Memory page | The Memory page is right. Edit the note there, or tell Pal *“remember …”* with the correct version |
| Installer blocked | SmartScreen → **More info → Run anyway** |

Still stuck? [Open an issue](https://github.com/zjmdong/studypal/issues/new/choose) with your operating system version, StudyPal version and the steps to reproduce. Never include API keys or private photos.

To help the developer find the cause, choose **Settings → About → Export diagnostic log**. StudyPal saves a zip file in your Downloads folder and shows it in File Explorer or Finder; attach it to the issue. The log records only what each part of StudyPal did since it started (camera, microphone, wake word, cloud response times, updates and errors) and its CPU and memory use. It never contains your conversations, photos, recordings, wake words, names, service addresses or keys.

## Uninstall

Uninstall StudyPal from **Windows Settings → Apps → Installed apps**. Tick *Delete app data* to also remove conversations and settings. Stored keys can be removed in **Credential Manager → Windows Credentials** (entries start with `StudyPal/`).

On macOS, quit StudyPal and move it from Applications to the Trash. Remove individual saved keys from Settings before uninstalling, or use Keychain Access. Conversations and settings stay in the folders listed under [Privacy and your data](#privacy-and-your-data); delete those folders to remove them.

## Known issues

- If you mention a change, such as a new test date or goal, without saying *“remember”*, Pal sometimes still answers with the old value. Say *“remember …”* to update it, and check the Memory page.
- Without *“remember”*, Pal occasionally says it noted something that wasn't saved, or says it didn't save something that is saved a moment later in the background. The Memory page is always right.
- After a plan moves to another day, asking about the original day may also mention the *moved to …* note.
- Projects can't be deleted yet. Archive them instead.
- Looking things up in memory can miss a note worded differently from your question.
- The usage panel can differ from the total by ¥0.01 because of rounding.
- Saying *“remember”* by voice in a live session, and memory on macOS, have had less testing than typed memory on Windows. Please [report](https://github.com/zjmdong/studypal/issues/new/choose) anything odd.
