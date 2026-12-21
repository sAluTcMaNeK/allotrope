<p align="center">
  <img src="assets/allotrope-logo.svg" alt="Allotrope" width="380">
</p>

<p align="center">
  <strong>English</strong> · <a href="README.fr.md">Français</a>
</p>

<p align="center">
  <strong>The same content, in all its forms.</strong><br>
  Convert and compress your images, videos, audio files and PDFs with a simple drag and drop,<br>
  and no file ever leaves your computer.
</p>

<p align="center">
  <a href="https://github.com/sAluTcMaNeK/allotrope/releases/latest"><strong>⬇ Download Allotrope</strong></a>
  &nbsp;·&nbsp; Free &nbsp;·&nbsp; Windows, macOS, Linux
</p>

<!-- Screenshots: put the images in docs/captures/ then uncomment.
<p align="center">
  <img src="docs/captures/home.png" alt="Allotrope home screen: drop zone" width="800">
</p>
-->

## 100% local

Online converters send your files to their servers. Allotrope does everything **on your own computer**:
your photos, contracts and family videos stay on your disk. The app works offline; the internet is only
used to check for a new version, if you want it to.

## What Allotrope does

| | |
|---|---|
| **Images** | JPG, PNG, WEBP, TIFF, BMP, GIF, ICO, JPEG XL… Conversion, compression (percentage, level or target size), resizing. **PNG → SVG**: turn a logo into a vector drawing. |
| **Video** | MOV, MP4, MKV, WEBM, GIF… Conversion, audio extraction, compression down to a target size (for an email, for example), with live progress. |
| **Audio** | MP3, M4A, OPUS, OGG, FLAC, WAV… Conversion with live progress. |
| **PDF tools** | Merge, reorder or delete pages, compress, extract images, PDF to images, PDF to Word, images to PDF, Word to PDF. |

And also:

- **Available in English and French.**
- **Batch processing**: drop dozens of files, they are processed in parallel.
- **Before / after preview** showing the space saved.
- **Presets**: save your favorite settings and reuse them in one click.
- **“Convert with Allotrope” right-click menu** in Windows Explorer.
- **Your originals are never changed**: every operation creates a new file.
- **Automatic updates**, signed and verified before installation (can be turned off).

## Installation

Download the file for your system from the
[latest release page](https://github.com/sAluTcMaNeK/allotrope/releases/latest):

| System | File |
|---|---|
| **Windows 10 and 11** (64-bit) | `Allotrope_…_x64-setup.exe` |
| **Windows, portable version** | `Allotrope_…_x64_portable.exe` (see below) |
| **macOS 11 or later** (Apple silicon: M1, M2…) | `Allotrope_…_aarch64.dmg` |
| **Linux** (64-bit) | `Allotrope_…_amd64.AppImage` (all distributions) |

### Portable version (Windows)

A single file you can run from anywhere (USB stick, personal folder…), with nothing to install.
It is **smaller** because it does not include FFmpeg: **images and PDF tools only, no audio or video**.
There is no right-click menu in Explorer, and you update it by downloading the new file. It is independent
from the installed version: each keeps its own settings, stored on the computer you use.

> **Windows says “Windows protected your PC”?** The installer is not signed with a paid certificate yet.
> Click *More info*, then *Run anyway*.
>
> **macOS refuses to open the app?** Right-click Allotrope in the Applications folder, then choose *Open*.

## Frequently asked questions

**Do I need Microsoft Word to convert a document to PDF, or a PDF to Word?**
No: Allotrope does both conversions itself, without any additional software.

**Will the Word document look exactly like the PDF?**
Not always. A PDF only contains text placed at coordinates: Allotrope rebuilds paragraphs, headings, lists,
tables and images, but a complex layout may change. A scanned PDF gives images, not editable text.

**What about my old `.doc` or `.odt` documents?**
Only the modern Word format (`.docx`) is accepted: save them in that format first.

**Why doesn't a file always reach the compression I asked for?**
Allotrope aims for the requested size, but stops before it ruins the file, or when there is nothing left to
gain (a PDF without images, for example). It then says so next to the result.

**Where are the new files saved?**
In `Documents/Allotrope` by default. You can choose another folder, or the original folder of each file,
in the Settings.

**How do I change the language?**
Allotrope follows your system language. You can also choose English or French in the Settings.

**How do I report a problem or suggest an idea?**
Open an [issue](https://github.com/sAluTcMaNeK/allotrope/issues).

## Open source components

Allotrope is built on [Tauri](https://tauri.app), [Svelte](https://svelte.dev),
[FFmpeg](https://ffmpeg.org) (LGPL build, shipped as a separate program with its license),
[pdf.js](https://mozilla.github.io/pdf.js/), [vtracer](https://github.com/visioncortex/vtracer),
[lopdf](https://github.com/J-F-Liu/lopdf), [office2pdf](https://crates.io/crates/office2pdf) and
[Typst](https://typst.app), the Nunito font and the [Lucide](https://lucide.dev) icons, among others.
The full list is available in the app, under *Settings › About*.

## Contributing

The guide to building Allotrope and publishing a release is in [DEVELOPPEMENT.md](DEVELOPPEMENT.md) (in French).

## License

Allotrope is released under the [MIT license](LICENSE).
