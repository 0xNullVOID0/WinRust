# chrome-rs

A small browser engine written from scratch. Not part of the installer. An own Cargo project (not in the workspace): it needs
`panic = "unwind"` because it catches a panic per page. Own `target\` and `Cargo.lock`. Test with `cargo test` in this folder or
`scripts\check.ps1`.

Read `ARCHITECTURE.md` first: the data flow, the module table and the decisions (why an item stream and not a box tree, how cookies
and CORS are limited, how stacking contexts are keyed). `README.md` is the user view, `ROADMAP.md` the plans, `corpus-m4/` the page corpus.

Flow in one line: `load.rs` (fetch, redirects, cookies) -> `dom.rs` -> `js.rs` (QuickJS) -> `css.rs` + `render.rs` (item stream) ->
`layout.rs` (placed text and boxes) -> `gfx.rs` (pixels). `main.rs` is the UI thread, `snap.rs` the headless modes for tests and timing,
`browse.rs` find, selection and hit-testing (window-independent, unit-tested), `store.rs` cookies and localStorage, `svg.rs` SVG.

`cookies_redirects_and_methods_over_http` is flaky: rerun before blaming a change.
