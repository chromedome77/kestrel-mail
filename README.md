<img align="right" src="ui/logo.png" width="84" alt="Kestrel Mail">

# Kestrel Mail

A desktop email client for **Windows and Apple silicon Macs**. Read several inboxes together, filter by sender, and pin the messages you want to come back to. Try the sample mailbox before connecting an account.

[Download source ZIP](https://github.com/chromedome77/kestrel-mail/archive/refs/heads/main.zip) · [Windows guide](packaging/README.txt) · [Mac guide](packaging/macos/README.txt) · [Mac builds](https://github.com/chromedome77/kestrel-mail/actions/workflows/macos.yml)

> Development is paused. I plan to resume work, with no date set.

![Kestrel Mail showing sender filters, a list of sample messages and an open newsletter](docs/sample-inbox.png)

*The Kestrel web interface with fictional messages. No account was connected.*

## Try the sample mailbox

Start with **Inbox**, choose **Unread** to narrow the list, then open a message and look at the sender badge. Try switching between a single line per message, rows with previews and cards. Demo mode keeps its mailbox separate and sends no mail.

| Platform | Run a built copy in demo mode |
| --- | --- |
| Windows 10 or 11, 64-bit with WebView2 | In the unpacked app folder, run `kestrel-mail.exe --demo` from Command Prompt. Keep `WebView2Loader.dll` beside the executable. |
| Apple silicon, macOS 12 or later with Safari 16 or later | Put the app in Applications, then run `"/Applications/Kestrel Mail.app/Contents/MacOS/kestrel-mail" --demo` in Terminal. |

For a **Mac build**, sign in to GitHub, open a successful [macOS build run](https://github.com/chromedome77/kestrel-mail/actions/workflows/macos.yml) and look under **Artifacts** for `KestrelMail-macos-arm64`. Unzip the download, then unzip the package inside. Artifacts expire. The source ZIP contains the project files and build scripts.

## Build from source

Kestrel uses Rust and Tauri with a [JavaScript interface](ui/). Run the commands from the project directory.

- **Windows** requires Rust with the MSVC toolchain, Visual Studio C++ Build Tools and WebView2. Save your work and close any running copy first. [`run.bat --demo`](run.bat) stops existing instances, builds and starts the sample mailbox. [`dist.bat`](dist.bat) creates a portable ZIP.
- **Mac** requires Rust via rustup and the Xcode command line tools. Run [`bash dist-mac.sh`](dist-mac.sh) and find the Apple silicon package in `dist/`.

For real accounts, see the provider notes in the [Windows](packaging/README.txt) or [Mac](packaging/macos/README.txt) guide.
