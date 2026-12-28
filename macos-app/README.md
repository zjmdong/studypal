# StudyPal for Mac, native interface

A SwiftUI interface on the same Rust backend as the other platforms. Needs Xcode 26 or later, Rust,
and the native libraries and models from `bash setup.sh`. Runs on macOS 13 and later, Apple silicon.

Open `StudyPal.xcodeproj` and press Run. Xcode builds the Rust backend first. Previews, breakpoints,
tests (⌘U) and Instruments work as in any other app. Without Xcode's window:

```bash
macos-app/build.sh debug     # or release; prints the path of the app
macos-app/build.sh test      # backend tests on the native host, then the Swift tests
macos-app/tour.sh <folder>   # walks through the debug app on test data, saves pictures of it
macos-app/build.sh clean     # deletes ~/Library/Caches/StudyPal-build
```

The tour stays in the background. `STUDYPAL_TOUR_FRONT=1` brings it to the front, which its pictures of
popovers and active colours need. A synthetic voice stands in for the microphone while a wake word is trained.

- `StudyPal/Backend`: calls into Rust. `StudyPal/Model`: state. `StudyPal/Views`: windows.
- `StudyPal/RichText`, `web/`: Markdown and formulas. The web interface's parser runs in a hidden
  page; the result is shown as native text.
- `../crates/host`: stands in for the parts of Tauri the backend uses. `../crates/mac`: the backend
  as a library.

Development builds use the identifier `com.studypal.mac` and their own keychain item, so they never
touch the data of an installed StudyPal. Tests and previews use a temporary folder.

The first launch after an update from the web interface reads its settings, and conversations from
before 0.3.0, out of the old WebKit storage (`Model/OldWeb.swift`). Nothing there is changed or deleted.
A test runs `frontend/settings.js` on the same old settings and compares every value.
