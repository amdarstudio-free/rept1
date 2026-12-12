fn main() {
    let mut res = winres::WindowsResource::new();
    res.set_icon("assets/rept-1.ico");
    if let Err(e) = res.compile() {
        panic!("winres compile failed: {e}");
    }
}
