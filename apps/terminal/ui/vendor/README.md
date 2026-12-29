# Vendored terminal files

Taken unchanged from the npm registry tarballs, and the fonts from their release archives. The Rust test in `src/vendor.rs` pins each SHA-256.

| File | Package | Version | License |
|---|---|---|---|
| `xterm.js`, `xterm.css` | `@xterm/xterm` | 6.0.0 | MIT (`xterm-LICENSE.txt`) |
| `addon-fit.js` | `@xterm/addon-fit` | 0.11.0 | MIT (`addon-fit-LICENSE.txt`) |
| `addon-webgl.js` | `@xterm/addon-webgl`, `lib/addon-webgl.js` | 0.19.0 | MIT (`addon-webgl-LICENSE.txt`) |
| `addon-unicode11.js` | `@xterm/addon-unicode11`, `lib/addon-unicode11.js` | 0.9.0 | MIT (`addon-unicode11-LICENSE.txt`) |
| `addon-unicode-graphemes.js` | `@xterm/addon-unicode-graphemes`, `lib/addon-unicode-graphemes.js` | 0.4.0 | MIT (`addon-unicode-graphemes-LICENSE.txt`) |
| `addon-image.js` | `@xterm/addon-image`, `lib/addon-image.js` | 0.9.0 | MIT (`addon-image-LICENSE.txt`) |
| `addon-serialize.js` | `@xterm/addon-serialize`, `lib/addon-serialize.js` | 0.14.0 | MIT (`addon-serialize-LICENSE.txt`) |
| `JetBrainsMono-Regular.woff2`, `JetBrainsMono-Bold.woff2`, `JetBrainsMono-Italic.woff2`, `JetBrainsMono-BoldItalic.woff2` | JetBrains Mono, release asset `JetBrainsMono-2.304.zip`, `fonts/webfonts/` | 2.304 | SIL OFL 1.1 (`JetBrainsMono-LICENSE.txt`) |
| `JuliaMono-Regular.woff2` | JuliaMono, release asset `JuliaMono-webfonts.zip`, `webfonts/JuliaMono-Regular.woff2` | 0.63.2 | SIL OFL 1.1 (`JuliaMono-LICENSE.txt`) |
| `SpaceGrotesk-wght.woff2` | Space Grotesk, release asset `SpaceGrotesk-2.0.0.zip`, `woff2/SpaceGrotesk[wght].woff2` | 2.0.0 | SIL OFL 1.1 (`SpaceGrotesk-LICENSE.txt`) |
| `mermaid.min.js` | `mermaid`, `dist/mermaid.min.js` | 12.4.1 | MIT (`mermaid-LICENSE.txt`) |
| `codemirror.js`, `codemirror.css` | `codemirror`, `lib/` | 5.65.21 | MIT (`codemirror-LICENSE.txt`) |
| `codemirror-markdown.js` | `codemirror`, `mode/markdown/markdown.js` | 5.65.21 | MIT (`codemirror-LICENSE.txt`) |

`addon-serialize.js` writes the screen of a tab as the text that draws it again, with its colours, its cursor and the modes that a program set (`ui/carry.js`). A tab that moves to a new window takes that text with it. The window loads the file the first time a tab moves. 0.14.0 is the release that came out with `@xterm/xterm` 6.0.0, and the tarball was checked against the registry's SHA-512 before the file was taken out. The package has no license file of its own: `addon-serialize-LICENSE.txt` is the license of the xterm.js repository at tag 6.0.0, the same text as `xterm-LICENSE.txt`.

`mermaid.min.js` draws the diagrams in the Markdown panel. It is the same file as the Agent's (`apps/agent/ui/vendor`), held to `MERMAID_SHA256` in `crates/mdrender/src/lib.rs`. The window loads it only when a file has a diagram. An upgrade replaces both copies in one PR.

xterm.js 6 draws its own scroll bar over the tab and scrolls in an element of its own. The `.xterm-viewport` element of xterm.js 5 is still in the page, and `xterm.css` still gives it a native scroll bar and a black ground. `ui/style.css` turns both off, because they showed under the last row.

`addon-webgl.js` is the GPU renderer of a tab (`ui/gpu.js`). 0.19.0 is the release that came out with `@xterm/xterm` 6.0.0, as is `@xterm/addon-fit` 0.11.0. The tarball was checked against the registry's SHA-512 before the file was taken out.

`addon-unicode11.js` gives a tab the Unicode 11 character widths (`wideEmoji` in `ui/main.js`), so an emoji is two cells wide as the Windows console host counts it. 0.9.0 is the release that came out with `@xterm/xterm` 6.0.0, checked the same way. It does not join characters: an emoji written with a variation selector, a flag, a keycap and a letter with a combining mark still differ from the console host's count.

`addon-unicode-graphemes.js` gives a tab the grapheme widths (`widthsFor` in `ui/main.js`): a flag, a family, a keycap and an emoji with a variation selector are two cells each, and a letter with a combining mark is one. These are the counts of Microsoft's newer console host, which the package carries (`src/host.rs`), so a tab uses them only on that host. 0.4.0 is the release that came out with `@xterm/xterm` 6.0.0, checked the same way.

`addon-image.js` draws pictures in a tab (`pictures` in `ui/main.js`): Sixel, and the inline image of iTerm2 (OSC 1337; PNG, JPEG or GIF). It holds its Sixel decoder as WebAssembly inside the file, so the page's content policy allows WebAssembly to compile (`'wasm-unsafe-eval'`, held by a test in `src/pictures.rs`). It loads only for a tab on Microsoft's newer console host, with limits for one tab that are below its own. It ignores an iTerm2 picture that names no `size`, and one that is not `inline=1`. 0.9.0 is the release that came out with `@xterm/xterm` 6.0.0, checked the same way.

The four `JetBrainsMono` files are the mono face of the window (`src/faces.rs`): a tab, the code in the Markdown panel, and each command or address that the window shows for a yes or a no. The rules in `ui/style.css` give them the font's own name, so they win over an installed copy and every machine shows the same face. `ui/main.js` loads them before the first tab opens, because a tab takes its cell size from the face that it finds. The window draws no ligature (`font-variant-ligatures: none`): a tab cannot, and a command must show each character as it is. The code of a rendered Markdown file is the one exception (`.md code`). The files are the ones of the release, unchanged: the archive `JetBrainsMono-2.304.zip` of v2.304 has SHA-256 `6f6376c6ed2960ea8a963cd7387ec9d76e3f629125bc33d1fdcd7eb7012f7bbf`. GitHub lists no digest for it, so each file was also held against the Git blob of the same path at the tag `v2.304`, and all five (with `OFL.txt`) are equal. The license reserves no font name.

`SpaceGrotesk-wght.woff2` is the display face of the window (`src/display.rs`): the title, the tabs, the buttons and the words of a rendered Markdown file. Before, a machine showed it only where it was installed, and Segoe UI everywhere else. It is the variable file of the release, with every weight from 300 to 700, so the window's 600 is a real weight (the static files of the release have no 600). The face has no italic; the window slants it. The file is unchanged but for its name: the release calls it `SpaceGrotesk[wght].woff2`, and a bracket is a pattern sign in `.gitattributes`. The archive `SpaceGrotesk-2.0.0.zip` of the tag `2.0.0` has SHA-256 `53b415577d4139248555300710bea0d268c7a5be67b93de53b716a9736cabffd`. GitHub lists no digest for it, so the file and `OFL.txt` were also held against the Git blobs of `fonts/woff2/SpaceGrotesk[wght].woff2` and `OFL.txt` at that tag, and both are equal. The license reserves no font name.

`JuliaMono-Regular.woff2` is the second font in the app. It draws the letters that a program styles by code point: the mathematical alphabets (bold, italic, script, fraktur, double-struck, sans, mono), their holes in the Letterlike block, and the small capitals. The mono faces of Windows hold almost none of them. The rule in `ui/style.css` names it "Styled Letters" and gives it those letters only (`unicode-range`), so every other character keeps the tab's own face (`src/letters.rs`). The file is the one of the release, unchanged: the archive `JuliaMono-webfonts.zip` of v0.63.2 has SHA-256 `1f5ac494f7e5433b690822418f0e7535b0e7503c7ea9650d06f60ca24f097191`, which is the digest that GitHub lists for it. The license reserves the name JuliaMono for the unchanged font, so do not subset or edit the file under that name.

The three `codemirror` files are the code editor of the Markdown panel (`ui/code.js`). The tarball was checked against the registry's SHA-512 before the files were taken out. The page links the style sheet. The window loads the two scripts the first time a file is edited, and no other mode or addon is bundled.
