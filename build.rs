fn main() {
    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/icon.ico");
        resource.set("ProductName", "CTRL+ALT+MONITOR");
        resource.set("FileDescription", "CTRL+ALT+MONITOR - Display Control System");
        resource.compile().expect("failed to compile Windows application resources");
    }
}
