# Work of others in ViewR

ViewR itself is free software under the [AGPL-3.0](LICENSE). It contains or learned from the work of others. Thank you.

## In the program

| What | For | License |
|---|---|---|
| [Montserrat](https://github.com/JulietaUla/Montserrat) | The font | SIL Open Font License 1.1, see `OFL.txt` |
| [heifer](https://crates.io/crates/heifer) | Reading HEIC and AVIF | MIT or Apache-2.0 |
| [image](https://github.com/image-rs/image) with `gif`, `png` and `image-webp` | Animated pictures | MIT or Apache-2.0 |
| [kamadak-exif](https://github.com/kamadak/exif-rs) | What a photo says about itself | BSD-2-Clause |
| [windows-rs](https://github.com/microsoft/windows-rs) | Calling Windows | MIT or Apache-2.0 |

They bring smaller libraries along. `Cargo.lock` lists all of them with their versions. The source and the full license text of each one
is at `https://crates.io/crates/<name>`.

## Ideas

No code was copied from these, but ViewR would be worse without them.

| Project | What we learned there | License |
|---|---|---|
| [ImageGlass](https://github.com/d2phap/ImageGlass) | Which entries Windows needs to offer a picture viewer, and trying again when a file is held for a moment while saving | GPL-3.0 |
| [rust-image-viewer](https://github.com/cosmokud/rust-image-viewer) | Loading ahead, pictures inside camera RAW files | MIT |
| [ViewRS](https://github.com/pandaJS404/ViewRS) | What a small viewer in Rust can do | MIT |

## kamadak-exif

```
Copyright (c) 2016-2023 KAMADA Ken'ichi.
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED.  IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.
```
