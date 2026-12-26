fn main() {
    println!("cargo:rerun-if-changed=shim");
    println!("cargo:rerun-if-env-changed=NN_SYSROOT");
    let sysroot = std::env::var("NN_SYSROOT").expect("source env.sh first");
    cc::Build::new().file("shim/display.c").include(format!("{sysroot}/usr/include")).compile("nnsplash");
}
