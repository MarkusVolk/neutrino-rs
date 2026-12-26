fn main() {
    println!("cargo:rerun-if-changed=shim");
    println!("cargo:rerun-if-env-changed=NN_SYSROOT");
    let sysroot = std::env::var("NN_SYSROOT").expect("source env.sh first");
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("gnu++23")
        .file("shim/hal_c.cpp")
        .include("shim")
        .include(format!("{sysroot}/usr/include/libstb-hal"))
        .flag("-fno-rtti")
        .flag("-fno-exceptions")
        .warnings(false);
    // headers only: libstb-hal itself links to these
    for name in ["libavcodec", "sdl3"] {
        let lib = pkg_config::Config::new().cargo_metadata(false).probe(name).expect(name);
        build.includes(lib.include_paths);
    }
    build.compile("nnhal");
    let pipewire = pkg_config::Config::new().probe("libpipewire-0.3").expect("libpipewire-0.3");
    cc::Build::new().file("shim/listen.c").includes(pipewire.include_paths).warnings(false).compile("nnlisten");
    println!("cargo:rustc-link-search=native={sysroot}/usr/lib");
    println!("cargo:rustc-link-lib=stb-hal");
    println!("cargo:rustc-link-lib=OpenThreads");
}
