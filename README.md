MATLAB MAT-file I/O in pure Rust

Reads and writes MAT-files: numeric, logical, char, cell, struct, sparse, `string` and `datetime`
arrays, and tables.

- Level-5 files (MATLAB `-v6` and `-v7`), compressed or not, in either byte order
- v7.3 files (MATLAB `-v7.3`, HDF5-based, no 2 GB limit on variables) through the pure-Rust
  [hdf5-pure](https://crates.io/crates/hdf5-pure) crate, with the default `v73` feature.
  They are written uncompressed: MATLAB only loads v7.3 files in the HDF5 1.8 format, which
  can't hold the compressed datasets hdf5-pure writes.

Text is written as UTF-16, like MATLAB does.

```rust
use matio_rs::MatFile;

MatFile::save("data.mat")?
    .var("a", 1f64)?
    .var("b", vec![1u16, 2, 3])?
    .var("c", "qwerty")?;

let a: f64 = MatFile::load("data.mat")?.var("a")?;
```

The lower-level [`pure`](https://docs.rs/matio-rs/latest/matio_rs/pure/) module works with
whole files in memory, writes v7.3 files (`MatFile::version`) and supports serde (`serde`
feature).

# From 1.x

Up to version 1.x, this crate wrapped the [MATIO](https://github.com/tbeu/matio) C library,
which needed cmake, zlib and a C toolchain. Version 2 keeps the same `MatFile`, `Mat`,
`MayBeFrom`, `MayBeInto` and `MatIO` API, without any C dependency. The main differences are:

- variable and field names must be valid MATLAB names
- the errors specific to the C library are gone from `MatioError`, which gains a `Pure`
  variant for the errors of the pure-Rust backend
- the `matio-rs-sys` crate is only used by the test suite, to cross-check the files written
  in Rust against the C library

# Development

The tests build the matio C library (`matio-rs-sys`), which needs cmake and zlib:

```sh
sudo apt install cmake zlib1g-dev
```

On Windows, install [LLVM](https://github.com/llvm/llvm-project/releases), then

```powershell
winget install cmake
vcpkg install zlib
```

and set the environment variable ZLIB_LIB_DIR to `<vcpkg>\packages\zlib_x64-windows\lib`.
