fn main() {
    println!("cargo:rerun-if-changed=nanosvg");
    cc::Build::new().file("nanosvg/svg.c").warnings(false).compile("nnsvg");
    println!("cargo:rustc-link-lib=m");
}
