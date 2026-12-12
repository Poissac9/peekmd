# Security

Please report security problems privately through
[GitHub's private vulnerability reporting](https://github.com/Poissac9/peekmd/security/advisories/new),
not in a public issue. Include the PeekMD version and the steps or file that trigger the problem.

Fixes ship as a new release, and the release notes carry
the `<!-- peekmd: important -->` marker so every running copy shows the red "Important update"
notice.

## What counts

- A file that makes PeekMD run code, write outside the place you saved to, or crash in a way
  that looks exploitable.
- A web page, X post or update feed that does the same through Open from URL or the updater.
- The updater installing something that isn't the `peekmd.exe` asset of a release in this
  repository.

Only the latest release is supported.
