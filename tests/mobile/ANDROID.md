# Android WebView applications

`saanru bundle --target android` builds the checked program for WebAssembly, places the complete page and its resources in an APK, compiles a Java Activity to DEX, zip-aligns the archive, signs it with a local development key and verifies the signature. It produces `dist/android/<package-name>.apk`.

Set `ANDROID_HOME` to the Android SDK (the legacy `ANDROID_SDK_ROOT` is also accepted). Install an Android platform at API 24 or newer and stable build-tools containing `aapt2`, `d8`, `zipalign` and `apksigner`. Saanru chooses the newest available numeric version of each. A JDK with `javac`, `jar` and `keytool`, and the same WASI SDK used for browser builds, are required. The host's SDK licenses and system images are managed by its owner. Building never downloads tools. API 24 is the OS floor. The runnable WebAssembly UI also needs Android System WebView with Chromium 137 or later and Wasm JSPI enabled.

```sh
saanru bundle examples/ui/starter --target android -o dist
adb -s DEVICE_SERIAL install -r dist/android/notebook.apk
adb -s DEVICE_SERIAL shell am start -n com.example.notebook/org.saanrulang.webhost.SaanruActivity
python3 -B tests/mobile/android.py target/release/saanru --browser
python3 -B tests/mobile/android.py target/release/saanru --device DEVICE_SERIAL
```

The development key defaults to `~/.android/debug.keystore`, with the Android debug alias and password. `SAANRU_ANDROID_DEBUG_KEYSTORE` can point to an isolated key location. If the file is missing, the command creates it. Rebuilds reuse the same certificate so `adb install -r` can update the app. This package uses versionCode 1 and the manifest's version as versionName. Distribution signing and Play App Bundles are separate workflows.

The Activity serves just this APK's bundled assets at a private HTTPS origin. It supplies JavaScript, CSS, font and Wasm MIME types and disables WebView file/content access. The application asks for no network permission. Android provides the keyboard, touch input and accessibility through WebView. DOM storage is enabled for page-side persisted settings. Screen-size and orientation changes keep the running view. On process death the page reloads and application data must come from persistent storage. Native GPU widgets, networking, deep links, file associations, arbitrary desktop FFI packages and Android system integration need additional adapters.

The APK check inspects the compiled manifest, DEX and Wasm, verifies APK alignment and signing, checks successive builds use the same certificate and compares the previous artifact after a failed rebuild. The optional `--browser` additionally extracts the exact archived site and edits a note in desktop Chromium. Pass an explicitly chosen disposable device or emulator to run the second check. It installs a separate test application ID, enters a note into the real WebView, verifies the accessibility result and uninstalls the test app.


An Ubuntu 24.04 arm64 build used OpenJDK 17, an API 29 framework and D8 8.3.37. Its 94,959-byte Notebook APK verified with v2 and v3 signatures. Desktop Chrome rendered the packaged page and added a note.

On an Apple silicon Mac, Android SDK Build Tools 36.0.0 and OpenJDK 21 built the Notebook twice. The `--device` check installed the APK on an Android 17 (API 37) arm64 emulator with Google WebView 145.0.7632.218. UI Automator typed `Orchid`, tapped **Add note**, found the new text in the accessibility tree, and removed the test package.
