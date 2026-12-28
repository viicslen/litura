fn main() {
    // cef-dll-sys copies libcef.so next to the binary.
    println!("cargo::rustc-link-arg=-Wl,-rpath,$ORIGIN");
}
