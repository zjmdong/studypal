# StudyPal for Mac

A SwiftUI interface on the Rust backend it shares with the Windows app. Needs Xcode 26 or later, Rust,
and the native libraries and models from `bash setup.sh`. Runs on macOS 13 and later, Apple silicon.

Open `StudyPal.xcodeproj` and press Run. Xcode builds the Rust backend first. Previews, breakpoints,
tests (⌘U) and Instruments work as in any other app. Without Xcode's window:

```bash
macos-app/build.sh debug     # or release; prints the path of the app
macos-app/build.sh package <folder> [official]   # a checked disk image and an update; "official" with the identity of the released app
macos-app/build.sh test      # backend tests, then the Swift tests
macos-app/build.sh cargo …   # any cargo command with the settings of this build
macos-app/tour.sh <folder> [main|live|boards|sidebar]   # walks through the debug app on test data, saves pictures of it
macos-app/update-test.sh <folder>   # updates copies of the debug app from a local release server
macos-app/build.sh clean     # deletes ~/Library/Caches/StudyPal-build
```

The tour stays in the background. `STUDYPAL_TOUR_FRONT=1` brings it to the front, which its pictures of
popovers and active colours need. A synthetic voice stands in for the microphone while a wake word is trained.
The live part needs a recorded desk in `STUDYPAL_TOUR_VIDEO`. The parts can run at the same time.

- `StudyPal/Backend`: calls into Rust. `StudyPal/Model`: state. `StudyPal/Views`: windows.
- `StudyPal/RichText`, `richtext/`: Markdown and formulas. markdown-it and KaTeX run in a hidden
  page; the result is shown as native text.
- `StudyPal/Icons.xcassets`: made from `../icons/interface.txt` by `xcrun swift scripts/interface-icons.swift`.
  Icons have the one colour of the text around them. Latin letters and digits are set in Bricolage Grotesque
  (`NSFont.brand`), Chinese in the font of the system.
- `../src/lib.rs`: the backend as a library. `../crates/host`: its commands and events. `../crates/updater`:
  updates, in the package format and with the key and checks of earlier versions.

Development builds use the identifier `com.studypal.mac` and their own keychain item, so they never
touch the data of an installed StudyPal. Tests and previews use a temporary folder.

The first launch after an update from the web interface reads its settings, and conversations from
before 0.3.0, out of the old WebKit storage (`Model/OldWeb.swift`). Nothing there is changed or deleted.
macOS may also still hold the window of the web interface; `StudyPalApp.swift` turns that restoration off,
because SwiftUI would otherwise open no window.
`../tests/fixtures/old-web-prefs.json` holds old settings and how the web interface read them; tests of both apps
compare every value.
