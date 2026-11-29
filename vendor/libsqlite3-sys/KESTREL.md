# libsqlite3-sys 0.30.1, with SQLite3 Multiple Ciphers

This is the crates.io `libsqlite3-sys` 0.30.1 (used by rusqlite 0.32) with one change: the bundled
SQLite source is replaced by the SQLite3 Multiple Ciphers amalgamation, so `mail.db` can be encrypted
without OpenSSL. `Cargo.toml` in the project root points to this folder with `[patch.crates-io]`.

| File in `sqlite3/` | Taken from |
| --- | --- |
| `sqlite3.c` | `sqlite3mc_amalgamation.c` |
| `sqlite3.h` | `sqlite3mc_amalgamation.h` |
| `sqlite3ext.h` | `sqlite3ext.h` |

Source: https://github.com/utelle/SQLite3MultipleCiphers/releases/tag/v2.6.1
(`sqlite3mc-2.6.1-sqlite-3.54.0-amalgamation.zip`, SHA-256
`3f25af603566a23c821d8e581778b5ece2a541d2435776de57b8d845c176815a`, checked 2026-11-16).
SQLite3 Multiple Ciphers is MIT licensed; SQLite is public domain.

The pregenerated Rust bindings are the original ones for SQLite 3.46. SQLite keeps its C interface
backward compatible, so they match the newer library; functions added since are simply not exposed.

The app uses the SQLCipher 4 scheme (`PRAGMA cipher='sqlcipher'; PRAGMA legacy=4`), so the database also
opens in other SQLCipher 4 tools with the recovery key shown in Settings.

To update: download a newer amalgamation zip from the releases page, check its SHA-256 against the
digest GitHub shows, copy the three files as above, update this note and run the tests.
