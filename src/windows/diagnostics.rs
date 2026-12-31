use std::process::Command;

pub fn report() {
    println!("Platform: Windows");
    let schtasks = Command::new("schtasks").arg("/?").output().is_ok();
    println!(
        "Background service (Task Scheduler): {}",
        if schtasks { "available" } else { "unavailable" }
    );
}
