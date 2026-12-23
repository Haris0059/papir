# papir

A small PDF reader for Windows 10/11 and Ubuntu 22.04+ (x64). The program is
called `reader`. Usage, exit codes, keys and the needed Linux packages are in
[scripts/package-readme.txt](scripts/package-readme.txt).

## Licence

Free for noncommercial use and for a company's own internal work. Selling Papir,
or including it in software that is sold, is not allowed. The binding terms are
in [LICENSE.md](LICENSE.md): PolyForm Noncommercial 1.0.0 or PolyForm Internal
Use 1.0.0, whichever fits. The source is public, but this is not an open source
licence.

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
