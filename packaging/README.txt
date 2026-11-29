Kestrel Mail
============

A private desktop mail client for Gmail, AOL, Yahoo, iCloud, Outlook and other IMAP mail.

To use
------
1. Unzip the whole KestrelMail folder anywhere (for example Documents).
2. Double-click kestrel-mail.exe.
3. Keep WebView2Loader.dll in the same folder as the exe. The app will not start without it.

To try it with a sample mailbox instead of your own mail, start it as:
    kestrel-mail.exe --demo

Requirements
------------
- Windows 10 or 11, 64-bit.
- Microsoft Edge WebView2 Runtime. Windows 11 already has it. On Windows 10, if the
  window stays blank, install the "Evergreen" runtime from
  https://developer.microsoft.com/microsoft-edge/webview2/

First start
-----------
The app is not code-signed, so Windows SmartScreen may say "Windows protected your PC".
Choose "More info", then "Run anyway".

Signing in
----------
- Gmail, AOL, Yahoo, iCloud: create an app password in your account's security settings
  and use that, not your normal password.
- Outlook / Microsoft 365: needs your own free Azure app registration. The add-account
  dialog lists the steps.

Where your data lives
---------------------
- Mail cache and settings: %LOCALAPPDATA%\KestrelMail (encrypted; Settings shows the state)
- Passwords, sign-in tokens and the mail cache's key: Windows Credential Manager (never in a file)

Save the recovery key from Settings > How your mail is protected somewhere off this PC. After
reinstalling Windows, unlock your mail with:
    kestrel-mail.exe --recovery-key XXXXXXXX-XXXXXXXX-...

To remove the app, delete this folder and %LOCALAPPDATA%\KestrelMail, and remove the
"KestrelMail" entries from Windows Credential Manager.
