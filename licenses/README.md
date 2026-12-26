# Offline license material inputs

`cargo xtask components` generates both `assets/third-party-components.json` and `assets/legal-notices.json`.
`cargo xtask components --check` performs the same collection in memory and compares both existing catalogs without writing or downloading anything.
Run `cargo fetch --locked` first to populate the source cache. Both commands use `--locked --offline` for Cargo metadata and tree queries.

The runtime coverage set is the union of the four existing targets selected by:

```text
cargo tree -p lapower --locked --offline --target TARGET --edges normal,no-proc-macro --prefix none --format {p}
```

Tree results are matched to full Cargo metadata package identities, retaining the package source internally.
The public component schema remains name/version/license; ambiguous same-name/version packages from different sources fail rather than merge.
This is a conservative feature-unified license coverage set, not an exact release compilation-unit graph.
Workspace application/protocol packages, build dependencies, development dependencies and procedural macro subgraphs are excluded.

The collector reads real package license, copyright, copying and notice files, including nested native source notices.
Test, example, benchmark and documentation fixture trees are excluded.
An explicit Cargo `license_file` is supported even when `license` is absent, using `LicenseRef-Cargo-license-file` in the component list.
Paths must stay within their package root after resolving links; invalid UTF-8 is rejected.
Text normalization changes CRLF to LF only. BOMs, whitespace and final-newline state remain intact; SHA-256 covers the entire normalized text.

## Supplemental source registry

`materials.json` records supplemental documents by exact component name, version and Cargo source, plus the bundled Fluent System Icons.
Each document records its local path, original URL, fixed upstream revision/version, original upstream path and normalized SHA-256.
These files were acquired while implementing the collection, then checked into `licenses/upstream/` or `licenses/authorities/`.
The generator never fetches missing material, substitutes a guessed license template or silently drops an unreviewed branch.

When upstream explicitly incorporates authoritative terms by URL, the original licensing statement and the referenced full terms are both retained.
For the HTML-only OSI and zlib references, `authorities/sources/` preserves the CRLF-normalized source snapshot, and `sourceSnapshot` records its hash.
The associated text files contain the complete referenced license text extracted from the indicated license element or PRE block.
Original authority placeholders remain unfilled; they are not attributed as new component-specific copyright notices.
Each affected component includes a clearly labeled project review document explaining this distinction in the offline reader.

To update supplemental materials, fetch the actual text from the new exact package revision, inspect its licensing scope, save the original text without trimming, update the registry hash and provenance, then regenerate and check both catalogs.
Review notes are project explanations, not additional grants. The offline reader displays review notes alongside the corresponding materials.
Full-text signatures reject obvious pointers, truncated terms and missing AND/WITH terms; they supplement the original material and provenance review and are not an automatic legal determination.

## Native material decisions

- hidapi includes the Rust wrapper MIT document and the bundled hidapi BSD/GPL/original files; `etc/hidapi/LICENSE.txt` is retained as a pointer alongside those full texts.
- aws-lc-sys includes its combined root license, `aws-lc/LICENSE` and `aws-lc/third_party/fiat/LICENSE`.
- OpenH264 uses the `source` feature on the applicable Linux/macOS targets. The Cisco source BSD license and the Rust wrapper's explicit BSD terms are separate. `tests/reference/BINARY_LICENSE` concerns a test Cisco binary and is excluded.

## Explicit upstream limitations and choices

- dunce 1.0.5: the fixed source declares `CC0-1.0 OR MIT-0 OR Apache-2.0` and supplies the full CC0 license only. The registry explicitly selects that supplied CC0 alternative, retains the declared expression, and explains the absent alternative documents in the catalog.
- objc2 and related packages: the exact upstream LICENSE.md, including its Apple SDK caveat, is retained together with its explicitly referenced authoritative terms. Upstream does not provide independent copyright lines for those current package texts; no author/year is invented.
