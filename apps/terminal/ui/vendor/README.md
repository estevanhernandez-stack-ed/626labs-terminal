# Vendored terminal files

Taken unchanged from the npm registry tarballs. The Rust test in `src/vendor.rs` pins each SHA-256.

| File | Package | Version | License |
|---|---|---|---|
| `xterm.js`, `xterm.css` | `@xterm/xterm` | 5.5.0 | MIT (`xterm-LICENSE.txt`) |
| `addon-fit.js` | `@xterm/addon-fit` | 0.10.0 | MIT (`addon-fit-LICENSE.txt`) |
| `mermaid.min.js` | `mermaid`, `dist/mermaid.min.js` | 12.4.1 | MIT (`mermaid-LICENSE.txt`) |

`mermaid.min.js` draws the diagrams in the Markdown panel. It is the same file as the Agent's (`apps/agent/ui/vendor`), held to `MERMAID_SHA256` in `crates/mdrender/src/lib.rs`. The window loads it only when a file has a diagram. An upgrade replaces both copies in one PR.