# papir

A small PDF reader for Windows 10/11 and Ubuntu 22.04+ (x64). The program is
called `reader`. Usage, exit codes, keys and the needed Linux packages are in
[scripts/package-readme.txt](scripts/package-readme.txt).

## Build and test

```sh
scripts/fetch-pdfium.sh       # pinned PDFium into ./pdfium/
cargo test --locked
scripts/package.sh            # dist/papir-<version>-<system>/ and its archive
```

A Linux package meant for release is built on Ubuntu 22.04 (the CI does that),
so that it runs on that and newer systems. On Windows, run the scripts in Git
Bash.

`scripts/smoke-linux.sh` and `scripts/smoke-windows.ps1` test the window of a
packaged program; see `.github/workflows/package.yml` for how they are called.

Licences of the linked crates are collected by cargo-about (`about.toml`). A
licence that is not listed there stops the packaging.
