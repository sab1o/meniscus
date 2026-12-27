# ZIP

Time and size belong together: a ZIP can always be made faster by making it larger. So neither is told without the other.

| Files | |
|---|---|
| `small-5000` | 5,000 text files of 32 KiB, numbered lines |
| `text` | 200 files of 512 KiB of sentences |
| `documents` | 1,000 files: text and tables, and files that are packed already, as .docx, .pdf and .jpg are |
| `source` | the Rust files of this project, eight times over |
| `random` | 128 MiB that cannot be made smaller |
| `packed` | 144 MiB that cannot be made smaller either, in files whose names say so |
| `few-large` | three text files of 256 MiB |

**As each comes:** Meniscus, `tar -a -cf`, `Compress-Archive`, and `7z a -tzip` where 7-Zip is installed.

**At the lightest level of each:** `tar --options zip:compression-level=1` and `Compress-Archive -CompressionLevel Fastest`. Meniscus always
packs at level 1 and has no other, so it cannot be compared at the usual level of the others. Level 1 is not the same in every
program either: look at the sizes.

**Unpacking** starts from one ZIP for all, made by `tar`: Meniscus, `tar -xf`, `Expand-Archive`, and Windows' ZIP folder through
`IFileOperation`. "A downloaded ZIP" carries Windows' mark of the web, and then every file that comes out of it has to carry it too.

- A ZIP counts only when another program takes the same files out of it: `tar` reads ours, ours reads the others.
- `Compress-Archive` and `Expand-Archive` are timed inside PowerShell, once it has started. `tar` is timed from its start to its end.
- Files that are packed already, by their names, go into our ZIP as they are. That is why `packed` is quick.
- "Compress to ZIP file" in Explorer's menu is not measured. It has no way to be started without its window.

`crates/meniscus/src/measure.rs`, or `dev\benchmark.ps1 -Only zip`.
