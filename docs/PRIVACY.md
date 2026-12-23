# What Proton Sift stores, and what it does not

Sift needs to know the name, size, date and folder of everything in your Drive. That list is sensitive, so this page says exactly where it goes.

## What Sift reads

Sift signs in to Proton and reads the metadata of your files. It decrypts names on your device. It never downloads the contents of a file or a thumbnail.

Sift changes your Drive only when you tell it to. The names of new and renamed folders and files are encrypted on your device before they are sent.

It talks to Proton's servers only. There is no telemetry, no crash reporting and no server of its own.

## What stays on the device

| What | Where | Protected by |
|---|---|---|
| The index: names, sizes, dates, folders, checksums | One file, `index.sift` | AES-256-GCM, with a random key |
| The key of that file | The system's key store | Fingerprint, face or passcode on phones |
| The keys that open your Drive | The system's key store | Fingerprint, face or passcode on phones |
| Your session at Proton | The system's key store | The key store. Alone it decrypts nothing |

Your password is not saved. A copy of `index.sift` is useless without its key. A file that was changed, or that belongs to another account, is thrown away and your Drive is read again.

The phone apps leave everything out of backups. They hide their content from screenshots (Android) and from the app switcher.

## Three ways to close it

- **Lock**: the index and the keys leave the memory. The encrypted file stays, so the next start is quick. This also happens by itself. On the desktop it happens after ten minutes without a click or a key. On Android it happens a minute after you leave the app. On iOS it happens when you leave the app, or after a minute if a scan was running.
- **Lock and erase index**: also deletes the file and its key. The next unlock reads your whole Drive again.
- **Sign out**: deletes the keys first, then the file and the session, and ends the session at Proton.

## Limits

- **An unlocked Linux keyring** can be read by every program that runs as you. The same is true for the Windows Credential Manager. Asking for your password or Windows Hello keeps people out, not programs. On Linux the question needs the polkit policy that the packages install. Without it, Sift unlocks without asking.
- **Memory can reach the disk** through swap or hibernation. Encrypt your swap if that matters to you. On Linux, Sift turns off core dumps for itself.
- **While Sift is open**, whoever controls the device can read what it shows.
- **A phone without a screen lock** cannot ask for you. Sift warns about that and continues only if you agree.
- Names are cleared from memory when the app locks. Copies that the user interface or the system made can stay there for longer.
