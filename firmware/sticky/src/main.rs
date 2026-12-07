#![no_std]
#![no_main]

mod device;
mod epd;

extern crate alloc;

esp_bootloader_esp_idf::esp_app_desc!();

use device::StickyHal;
use embedded_hal::delay::DelayNs;
use esp_hal::gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull};
use esp_hal::spi::master::{Config as SpiConfig, Spi};
use esp_hal::spi::Mode;
use esp_hal::time::Rate;
use esp_hal::{delay::Delay, Config};

use minios_hal::Hal;
use minios_kernel::{Kernel, SplashApp};

#[esp_hal::main]
fn main() -> ! {
    esp_println::println!("minios: entry");
    let peripherals = esp_hal::init(Config::default());
    esp_println::println!("boot: hal init done");
    esp_alloc::psram_allocator!(peripherals.PSRAM, esp_hal::psram);
    esp_println::println!("boot: psram heap up");

    let mut power_hold = Output::new(peripherals.GPIO45, Level::High, OutputConfig::default());
    power_hold.set_high();
    let mut power_lock = Output::new(peripherals.GPIO46, Level::High, OutputConfig::default());
    power_lock.set_high();

    let mut epd_en = Output::new(peripherals.GPIO47, Level::High, OutputConfig::default());
    epd_en.set_high();
    let mut delay = Delay::new();
    delay.delay_ms(100);
    esp_println::println!("boot: en high");

    let spi = Spi::new(
        peripherals.SPI2,
        SpiConfig::default()
            .with_frequency(Rate::from_mhz(10))
            .with_mode(Mode::_0),
    )
    .unwrap()
    .with_sck(peripherals.GPIO13)
    .with_sio0(peripherals.GPIO14);

    let dc = Output::new(peripherals.GPIO16, Level::High, OutputConfig::default());
    let rst = Output::new(peripherals.GPIO17, Level::High, OutputConfig::default());
    let cs = Output::new(peripherals.GPIO15, Level::High, OutputConfig::default());
    let busy = Input::new(
        peripherals.GPIO18,
        InputConfig::default().with_pull(Pull::None),
    );

    let (mut epd, controller) = match epd::Epd::new(spi, dc, rst, cs, busy) {
        Ok(found) => found,
        Err(e) => {
            esp_println::println!("panel probe failed: {:?}", e);
            loop {
                delay.delay_ms(1000);
            }
        }
    };
    esp_println::println!("panel: {:?}", controller);
    esp_println::println!("boot: panel ready");

    let button_cfg = InputConfig::default().with_pull(Pull::Up);
    let ai = Input::new(peripherals.GPIO4, button_cfg);
    let up = Input::new(peripherals.GPIO5, button_cfg);
    let down = Input::new(peripherals.GPIO6, button_cfg);

    let mut hal = StickyHal::new(epd, ai, up, down);
    let mut kernel = Kernel::new(epd::W as u16, epd::H as u16);
    let mut app = SplashApp::new();
    let mut last_errors = 0;
    let mut next_beat = 0u64;

    esp_println::println!("minios 0.1 on reTerminal Sticky");
    kernel.boot(&mut hal, &mut app);
    esp_println::println!("boot card on panel");

    loop {
        kernel.step(&mut hal, &mut app);
        let errors = hal.refresh_errors();
        if errors != last_errors {
            esp_println::println!("panel errors: {}", errors);
            last_errors = errors;
        }
        let now = hal.now_ms();
        if now >= next_beat {
            esp_println::println!(
                "alive {}s refreshes={} errors={}",
                now / 1000,
                hal.refresh_count(),
                errors
            );
            next_beat = now + 5000;
        }
        delay.delay_ms(10);
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    esp_println::println!("panic: {}", info);
    loop {}
}
