fn main() {
    #[cfg(windows)]
    winres::WindowsResource::new()
        .set("ProductName", "Velocity Browser")
        .set("FileDescription", "Velocity high-performance browser")
        .compile()
        .expect("Windows resource compilation failed");
}
