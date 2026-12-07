#![no_std]
#![no_main]

use esp_hal::{delay::Delay, Config};

#[esp_hal::main]
fn main() -> ! {
    let _peripherals = esp_hal::init(Config::default());
    let delay = Delay::new();
    esp_println::println!("minios 0.1 skeleton on reTerminal Sticky");
    loop {
        delay.delay_msecs(1000);
        esp_println::println!("tick");
    }
}
