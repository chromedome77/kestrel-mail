Kestrel Mail for Mac
====================

A private desktop mail client for Gmail, AOL, Yahoo, iCloud, Outlook and other IMAP mail.
This build is for Macs with Apple silicon (M1 or later).

To use
------
1. Unzip, then drag "Kestrel Mail.app" into your Applications folder.
2. Open it from Applications or Launchpad.

To try it with a sample mailbox instead of your own mail, run this in Terminal:
    "/Applications/Kestrel Mail.app/Contents/MacOS/kestrel-mail" --demo

Requirements
------------
- A Mac with Apple silicon, macOS 12 Monterey or later (Safari 16 or later installed).

First start
-----------
The app is not signed with an Apple Developer ID or notarized, so macOS blocks it the first
time with "Kestrel Mail cannot be opened" or "Apple could not verify...". To allow it:
- Open System Settings > Privacy & Security, scroll down and choose "Open Anyway" next to
  Kestrel Mail, then confirm.
- Or, in Terminal:
    xattr -dr com.apple.quarantine "/Applications/Kestrel Mail.app"

The first time the app saves or reads a password, macOS asks whether kestrel-mail may use
the "KestrelMail" items in your keychain. Choose "Always Allow". After installing a newer
build, macOS may ask once more.

Signing in
----------
- Gmail, AOL, Yahoo, iCloud: create an app password in your account's security settings
  and use that, not your normal password.
- Outlook / Microsoft 365: needs your own free Azure app registration. The add-account
  dialog lists the steps.

Where your data lives
---------------------
- Mail cache and settings: ~/Library/Application Support/KestrelMail (encrypted; Settings
  shows the state)
- Passwords, sign-in tokens and the mail cache's key: your login keychain, as "KestrelMail"
  items (never in a file)

Save the recovery key from Settings > How your mail is protected somewhere off this Mac. If
the keychain item is ever lost, unlock your mail with:
    "/Applications/Kestrel Mail.app/Contents/MacOS/kestrel-mail" --recovery-key XXXXXXXX-XXXXXXXX-...

To remove the app, move "Kestrel Mail.app" to the Bin, delete
~/Library/Application Support/KestrelMail, and remove the "KestrelMail" items in the
Keychain Access app.
