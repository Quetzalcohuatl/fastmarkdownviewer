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
