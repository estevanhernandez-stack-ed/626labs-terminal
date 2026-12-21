# Vendored files

The report window draws Mermaid diagrams from a copy bundled in the app. Nothing loads from a CDN.

| File | Source | Version | SHA-256 |
| --- | --- | --- | --- |
| `mermaid.min.js` | npm `mermaid`, `dist/mermaid.min.js` | 12.4.1 | `9b5293fd4b93ee841010d1089147c585d2a29a7f9605070d2a0d8d3c32f90820` |

`mermaid-LICENSE.txt` is Mermaid's MIT licence.

The hash is `MERMAID_SHA256` in `crates/mdrender/src/lib.rs`. A test in `src/report.rs` fails when the file and the hash differ. The Terminal bundles the same file (`apps/terminal/ui/vendor`) and has the same test. An upgrade is its own PR: replace both files, update the version and the hash here, in the Terminal's README and in `mdrender`, and run the tests of both apps.
