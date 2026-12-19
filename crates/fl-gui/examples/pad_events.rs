//! Prints every gamepad gilrs sees and each event it reports, for checking a controller's
//! button mapping on a new platform. Runs until Ctrl+C.

fn main() {
    let mut g = gilrs::Gilrs::new().expect("gilrs");
    for (id, pad) in g.gamepads() {
        println!(
            "pad {id}: {:?} uuid {:x?} mapping {:?}",
            pad.name(),
            pad.uuid(),
            pad.mapping_source()
        );
    }
    loop {
        while let Some(e) = g.next_event() {
            println!("{:?} {:?}", e.id, e.event);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
