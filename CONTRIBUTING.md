# Contributing

Bug reports, ideas and pull requests are welcome.

## Reporting a bug

Open an [issue](https://github.com/Poissac9/peekmd/issues/new/choose) with the version, your
Windows build, and what you did. If a specific file triggers it, attach the smallest version
of that file you can make. If PeekMD crashed, `%LOCALAPPDATA%\PeekMD\crash.log` helps.

## Pull requests

1. Build and test before you push:

   ```powershell
   cargo build --profile fast -p peekmd-app
   cargo test --workspace --exclude gpui
   ```

2. Keep each pull request to one change. A fix and a refactor are two pull requests.
3. Logic that doesn't need a window goes in `peekmd-core`, `peekmd-md` or `peekmd-web`, with
   unit tests. The UI crate `peekmd-app` should stay thin.
4. Changes to `vendor/gpui` need an entry in `vendor/gpui/PEEKMD_PATCHES.md` saying what was
   changed and why.
5. Anything that claims to be faster needs numbers from `tools/bench.py` before and after, on
   the same machine.

PeekMD starts in about 85 ms to its first frame and stays under 15 MiB; CI fails a release
build that's bigger. New dependencies need a reason.

## Releasing

Bump `version` in the root `Cargo.toml`, commit, then tag and push:

```powershell
git tag v0.2.3
git push origin v0.2.3
```

The release workflow builds `peekmd.exe`, attaches it to a GitHub release and running copies
pick it up within 2 hours. Put `<!-- peekmd: important -->` in the release notes for fixes
everyone should install now.
