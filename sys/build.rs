use std::path::PathBuf;

fn main() {
    let out = cmake::Config::new("matio")
        .define("MATIO_SHARED", "OFF")
        .define("MATIO_MAT73", "OFF")
        .build();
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
