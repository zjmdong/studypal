# StudyPal for Windows

The native interface: WinUI 3 and C#, compiled ahead of time, without a web view. The backend is the same Rust code as on the Mac, called through the C functions in `src/native_host.rs`.

## Building

You need Visual Studio 2026 with the workloads *WinUI application development*, *.NET desktop development* and *Desktop development with C++*, plus Rust. Run `setup.ps1` in the repository once; it fetches the models and libraries. A release build also needs Python 3, and builds OpenCV once more the first time (`opencv.ps1`, a few minutes).

Open `StudyPal.sln`, choose `x64` and press F5. Or use the script:

| Command | Result |
| --- | --- |
| `build.ps1 run` | builds and starts the development app |
| `build.ps1 test` | all tests of the interface |
| `build.ps1 tour <folder>` | walks through the app on throwaway data and saves pictures; with `-Configuration Release` through the compiled one, where some casts fail that work in a debug build |
| `build.ps1 release` | the compiled app in `out\StudyPal` |
| `build.ps1 package <folder>` | the same as a zip file |
| `build.ps1 installer <folder>` | the setup program; needs NSIS 3 |
| `build.ps1 clean` | deletes everything built here |

A development build is called `com.studypal.windows`. Its data (`%APPDATA%\com.studypal.windows`) and its credential entries (`StudyPal Development`) are its own, and it does not look for updates. `-Official` builds with the identity of the released app.

## Parts

- `Core`: everything without a window. Commands and events of the backend, conversations and projects, settings, texts.
- `StudyPal`: the app. `Views/RichTextView.cs` shows Markdown and formulas.
- `richtext`: a small Rust library that reads Markdown and lays out formulas.
- `Tests`: tests of `Core`, some with the real backend on a folder of its own.

## Texts

The code uses the Chinese text as the key: `Tr("新对话")`. `Core/Strings/en.json` is made from the Mac app's catalogue with `build.ps1 strings`; texts that only this app has go into `en.windows.json`. A test fails when one is missing.

## Icons and typeface

`icons.txt` gives the icons of `../icons/interface.txt` the codes of Segoe Fluent Icons. `dotnet run fonts.cs` makes the icon font from it and `../icons/interface-outlines.txt`, and unpacks Bricolage Grotesque from `frontend/fonts`. Run it after a change and commit both fonts. Icons have the colour of the text. Bold is `FontWeights.Bold`: Microsoft YaHei has no semibold.

## Setup program and updates

`build.ps1 installer <folder> -Official` makes `StudyPal_<version>_x64-setup.exe`. It keeps the name, the folder, the registry entries and the command line (`/S`, `/P`, `/UPDATE`, `/R`, `/ARGS`, `/NS`, `/D=`) of the earlier Tauri setup, so it replaces an installed StudyPal of either kind, and earlier versions can start it as an update. Without `-Official` it installs the development app for the present user only, under its own name. The package has to be signed with the update key and its version, as before: `cargo tauri signer sign --app-version <version>`.

A file that leaves the package goes into `DeleteOldFiles` in `installer/installer.nsi`, or it stays on the computers of the people who update.

To try an update, build two versions with `-Trial -Version <version>`. "StudyPal Trial" has its own name, data and credentials, and its backend takes `STUDYPAL_UPDATE_ENDPOINT` and `STUDYPAL_UPDATE_PUBLIC_KEY`, for sources on `127.0.0.1` only.
