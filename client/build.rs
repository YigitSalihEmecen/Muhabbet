fn main() {
    println!("cargo:rustc-link-arg-bins=-ObjC");
    println!("cargo:rustc-link-arg-examples=-ObjC");
}
