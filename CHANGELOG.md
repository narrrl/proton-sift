# Changelog

## Unreleased

## 0.1.4

- A file that is not what its author signed is no longer opened or compared. The signature is now checked first (proton-sdk 0.20).
- Reading the details of photos, and of files to compare, uses all processor cores (proton-sdk 0.19.2).
- Linux: another program can no longer use up the memory of Sift over the session bus (zbus 5.19.3).

## 0.1.3

- Details of files in many folders come with far fewer requests to Proton (proton-sdk 0.19).

## 0.1.2

- You stay signed in when the system's key store refuses to save a renewed session for a moment. Sift saves it again until it succeeds. Before, the next start asked for a new sign-in.
- The OpenPGP library is updated and wipes secrets from memory in more places (rPGP 0.23.1).

## 0.1.1

- Space map: select several files and folders of a folder and move them to the trash together. Hold one on a phone, right-click it on a computer, or choose Select.
- After you move the open folder to the trash, the space map shows the folder above it. Before, it stayed in the trashed folder and there was no way back up.

## 0.1.0

First public release, for Android, iOS, Linux and Windows.

- Overview, space map, big chunks and computers show where the space in your Proton Drive went.
- Duplicates finds files and whole folders with the same content without downloading them.
- Clean up: move things to the trash with an undo, go through the trash, delete older versions, and create, rename and move folders.
- Changes wait in a queue: choose the next thing while Sift works on the last one, and undo everything it moved to the trash at once.
- Sift reads the latest state before each change and leaves alone what was changed since you looked. One copy of each duplicate always stays.
- The index is one encrypted file with its key in the system's key store. Lock, erase or sign out at any time.
