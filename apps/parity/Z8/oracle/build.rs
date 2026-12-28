fn main() {
    println!("cargo:rerun-if-changed=native/pace.c");
    println!("cargo:rerun-if-changed=native/pace.h");
    cc::Build::new().file("native/pace.c").include("native").opt_level(2).compile("pace");
}
