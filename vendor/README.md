# Patched crates

Copies of crates.io crates with a local change, applied through
`[patch.crates-io]` in `.cargo/config.toml`. Each copy is the published
release, unchanged except for what is listed here. The copy is Proton
Stream's, which measured the change on a TV; opening a Drive archive here
unlocks the same chain of node keys.

## pgp 0.23.0

Unlocking a Proton node key runs an iterated and salted S2K: the salt and
passphrase, repeated to tens of megabytes, go through SHA-256. rPGP feeds
that input to a boxed hasher one salt and one passphrase at a time, so a
single unlock makes millions of calls of a few dozen bytes each. On a TV, a profile of a
library crawl spent about half of the S2K time copying those small pieces
into the hasher's block buffer, and only a third hashing.

`derive_key` in `src/types/s2k.rs` now builds about 8 KiB of whole
`salt || passphrase` repetitions once and feeds that, then the remainder.
The hashed bytes are exactly the same; a test in that file compares the
new loop with the upstream one over hash algorithms, counts and passphrase
lengths, and the upstream known-answer test still passes. This applies on
every target.

The change in the copy:

- `src/types/s2k.rs`: the feeding loop of `IteratedAndSalted`, and the
  test `chunked_iterated_matches_upstream`.
- `Cargo.toml`: the `[[example]]` and `[[test]]` tables removed, as the
  examples, tests and benches are not copied.
- Only `src`, `Cargo.toml`, the licenses and `README.md` are copied.

## Dropping a patch

Delete the copy and its line in the `[patch.crates-io]` table of
`.cargo/config.toml`.
