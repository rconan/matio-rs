use std::path::PathBuf;

fn main() {
    let mut config = cmake::Config::new("matio");
    config
        .define("MATIO_SHARED", "OFF")
        .define("MATIO_MAT73", "OFF");
    // Point CMake at an explicitly provided zlib (required on Windows): without it,
    // matio's `find_package(ZLIB)` can fail and matio is silently built without
    // compression support
    println!("cargo:rerun-if-env-changed=ZLIB_LIB_DIR");
    println!("cargo:rerun-if-env-changed=ZLIB_INCLUDE_DIR");
    if let Ok(lib_dir) = std::env::var("ZLIB_LIB_DIR") {
        let lib_dir = PathBuf::from(lib_dir);
        let library = if cfg!(target_os = "windows") {
            lib_dir.join("z.lib")
        } else {
            lib_dir.join("libz.a")
        };
        let include_dir = std::env::var("ZLIB_INCLUDE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| lib_dir.join("..").join("include"));
        config
            .define("ZLIB_LIBRARY", &library)
            .define("ZLIB_INCLUDE_DIR", &include_dir);
    }
    let out = config.build();

    // reading compressed (MATLAB -v7) files needs zlib
    let matio_config = out.join("build").join("src").join("matioConfig.h");
    let matio_config = std::fs::read_to_string(&matio_config)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", matio_config.display()));
    if !matio_config.contains("#define HAVE_ZLIB 1") {
        panic!(
            "matio was built without zlib support: install zlib, or set ZLIB_LIB_DIR \
             (and ZLIB_INCLUDE_DIR) to its location"
        );
    }
    println!(
        "cargo:rustc-link-search={}",
        dbg!(out.join("lib").display())
    );
    println!(
        "cargo:rustc-link-search={}",
        dbg!(out.join("lib64").display())
    );

    if cfg!(target_os = "windows") {
        println!("cargo:rustc-link-lib=libmatio");
        if let Ok(lib_dir) = std::env::var("ZLIB_LIB_DIR") {
            println!("cargo:rustc-link-search={}", lib_dir);
        } else {
            panic!("ZLIB_LIB_DIR environment variable not set");
        }
        println!("cargo:rustc-link-lib=z");
    } else {
        println!("cargo:rustc-link-lib=matio");
        println!("cargo:rustc-link-lib=z");
    }

    println!("cargo:rerun-if-changed=wrapper.h");

    let bindings = bindgen::Builder::default()
        .clang_arg(&format!("-I{}", out.join("include").display()))
        .clang_arg("-Imatio/src")
        .header("wrapper.h")
        // only matio's own API: system headers (stdio.h, ...) would bring in libc items such
        // as `_IO_FILE`, whose generated layout checks break with some toolchains
        .allowlist_function("Mat_.*")
        .allowlist_type("mat_.*|matvar_t|matio_.*")
        .allowlist_var("MAT.*")
        .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()))
        .generate()
        .expect("Unable to generate bindings");

    let out_path = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    bindings
        .write_to_file(out_path.join("bindings.rs"))
        .expect("Couldn't write bindings!");
}
