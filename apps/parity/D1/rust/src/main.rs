fn main() {
    draw_reference::write(std::env::args().nth(1).expect("the folder to write to").as_ref());
}
