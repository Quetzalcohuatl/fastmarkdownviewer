# v0.2.9 versus the graphics upgrade

Measured December 12, 2026 on Windows 11 Pro build 26300 and an AMD Ryzen 9 9950X. Both binaries and CPU-layout examples were built locally with the repository's locked Rust 1.95 release profile. The v0.2.9 source was `c2053cd`, the verified release tree. [PR #23](https://github.com/Quetzalcohuatl/fastmarkdownviewer/pull/23) was `710fa7c`.

## Native opening and memory

Five fresh processes per version and case, in randomized order. The timer stops when Windows reports a visible window with the expected document title. Memory is sampled 1.5 seconds later. Each process gets a temporary profile. The restored session starts with five 100 KiB tabs and the third tab selected at a saved scroll offset.

| Case | v0.2.9 opening ms | #23 opening ms | v0.2.9 working set MiB | #23 working set MiB |
|:--|--:|--:|--:|--:|
| Ordinary 5 KiB | 182 | 183 | 131.2 | 106.2 |
| Dense 2 MiB | 466 | 487 | 316.0 | 291.1 |
| Restore five tabs | 227 | 223 | 142.1 | 116.6 |

The working set fell by about 25 MiB in each case. Native opening times overlap across runs. Window visibility is a startup proxy and does not measure first content presentation. [Raw native samples](windows-native.csv)

## Scrolling CPU layout

Five fresh processes per version and fixture, each with 30 scrolling frames. The table summarizes the median of each process's median and p95. This example measures UI layout without GPU or presentation work.

| Fixture | v0.2.9 median ms | #23 median ms | v0.2.9 p95 ms | #23 p95 ms |
|:--|--:|--:|--:|--:|
| Ordinary 5 KiB | 0.75 | 0.75 | 1.05 | 1.08 |
| Rich 100 KiB | 10.49 | 10.88 | 11.35 | 11.61 |
| Dense 2 MiB | 248.36 | 254.77 | 256.33 | 259.66 |
| 24 SVG images | 0.19 | 0.21 | 0.50 | 0.59 |

The two builds show similar scrolling times. Most of the dense document still participates in layout on each scroll frame. [Raw layout samples and fixture hashes](windows-layout.csv)

## Reproduce

Build `FastMarkdownViewer` and `reading_benchmark` on both revisions with `cargo build --release --locked --bin FastMarkdownViewer --example reading_benchmark`. Generate the fixtures with [generate.ps1](../../architecture/fixtures/generate.ps1). The native harness uses Python and `psutil`.

```powershell
python experiments/releases/measure-windows-open.py --baseline $BaseExe --candidate $UpgradeExe --fixtures $Fixtures --output native.csv
python experiments/releases/measure-layout.py --baseline $BaseLayout --candidate $UpgradeLayout --fixtures $Fixtures --output layout.csv
```

## Native executable hashes

- v0.2.9 `018ffbab677373fbfdfe1847bb928853834b489d18a730bf6a9ee582b7416db7`
- PR #23 `b5d1394d9419594c9101a05642086537cd967a7c2b6850bfef63ec6aa6cca30a`

## Parse-cache experiment

We also tested caching a complete, owned Markdown event stream for files of at
least 128 KiB. The parser options and the layout, heading, selection, and Find
paths stayed the same. The prototype avoided reparsing on each frame but rebuilt
the widget layout. The baseline for this experiment was the same v0.2.9 build.

| Dense 2 MiB fixture | Baseline | Parse cache |
|:--|--:|--:|
| Median CPU layout per scroll frame | 243.05 ms | 233.53 ms |
| Median per-run scroll-frame p95 | 253.48 ms | 242.56 ms |
| One-tab working set | 250.75 MiB | 283.20 MiB |
| Five-tab working set | 261.42 MiB | 325.49 MiB |

Layout uses five fresh processes per build. Working-set samples use a separate
three-run batch taken at the reading benchmark's tab lifecycle checkpoints.
The parse cache adds too much resident memory for the small improvement, so it
was discarded. The next design needs to avoid laying out every offscreen block
while preserving navigation and selection across the complete document.
[Layout samples](windows-parse-cache-layout.csv) · [Memory samples](windows-parse-cache-memory.csv)

## Find on the dense fixture

With Find open and the query set to `e` (>10,000 matches), two prototypes
restricted highlight rendering to the visible range of text. One scanned the
recorded text regions before painting. The other recorded the visible range
during layout. Each comparison used three fresh processes per build, with 30
scrolling frames per process.

| Approach | Baseline median ms | Prototype median ms | Baseline p95 ms | Prototype p95 ms |
|:--|--:|--:|--:|--:|
| Scan text regions before painting | 241.34 | 254.46 | 245.99 | 264.19 |
| Track the visible range during layout | 236.69 | 244.05 | 247.38 | 257.48 |

Both prototypes increased scrolling time and were discarded. A UI regression
test covers wrapping from the first Find result to an offscreen result.
[Region scan samples](windows-find-region-scan.csv) · [Recorded range samples](windows-find-visible-range.csv)

## Follow-up dependency upgrade

[Dependabot #24](https://github.com/Quetzalcohuatl/fastmarkdownviewer/pull/24)
proposes the next graphics versions. Its Windows and native checks failed on
API compatibility, including the changed SVG font and image interfaces.
