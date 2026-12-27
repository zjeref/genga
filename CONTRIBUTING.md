# Helping with Genga

**Something is wrong?** Open an issue with the command or the clicks, what you expected, what came out (a picture helps), and the answer of `genga doctor`.

**You want to change code?** For anything bigger than a small fix, open an issue first, so that we agree before you spend time on it.

```
cargo test -p genga-geo                 # one crate at a time; the whole workspace is big
cargo run --release -p genga -- help
```

`CLAUDE.md` has the map of the code and its rules, for people and for coding agents. The two that matter most: a new feature is an operator first, and no code or assets from Blender, because it is under the GPL.

What you contribute is licensed like Genga itself: MIT or Apache-2.0, as the user chooses.
