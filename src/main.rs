#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    println!("ALT+MONITOR - display profile manager");
    println!("The Windows CCD capture/restore engine is coming next.");
}

#[cfg(test)]
mod tests {
    #[test]
    fn application_starts() {
        // Keeps a basic test target in place for the initial CI pipeline.
        assert_eq!(2 + 2, 4);
    }
}
