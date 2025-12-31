use btleplug::api::{Central, CharPropFlags, Manager as _, Peripheral as _, ScanFilter, WriteType};
use btleplug::platform::Manager;
use futures::stream::StreamExt;
use std::error::Error;
use std::io::{self, Write};
use std::time::Duration;
use tokio::time::sleep;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let manager = Manager::new().await?;
    let adapters = manager.adapters().await?;
    if adapters.is_empty() {
        eprintln!("No Bluetooth adapters found.");
        return Ok(());
    }
    let adapter = &adapters[0];

    println!("Scanning for devices for 5 seconds...");
    adapter.start_scan(ScanFilter::default()).await?;
    sleep(Duration::from_secs(5)).await;

    let peripherals = adapter.peripherals().await?;
    if peripherals.is_empty() {
        eprintln!("No devices found.");
        return Ok(());
    }

    println!("\nFound Devices:");
    for (i, p) in peripherals.iter().enumerate() {
        let properties = p.properties().await?.unwrap_or_default();
        let name = properties
            .local_name
            .unwrap_or_else(|| "Unknown".to_string());
        println!("[{}] {} ({})", i, name, p.address());
    }

    let selection = get_user_input("\nSelect device index: ");
    let index: usize = selection.trim().parse().expect("Invalid number");
    let peripheral = &peripherals[index];

    println!("Connecting to {}...", peripheral.address());
    peripheral.connect().await?;
    println!("Connected. Discovering services...");
    peripheral.discover_services().await?;

    let chars = peripheral.characteristics();

    // Filter for characteristics we can write to
    let write_chars: Vec<_> = chars
        .iter()
        .filter(|c| {
            c.properties.contains(CharPropFlags::WRITE)
                || c.properties.contains(CharPropFlags::WRITE_WITHOUT_RESPONSE)
        })
        .collect();

    // Filter for characteristics that send notifications (responses)
    let notify_chars: Vec<_> = chars
        .iter()
        .filter(|c| {
            c.properties.contains(CharPropFlags::NOTIFY)
                || c.properties.contains(CharPropFlags::INDICATE)
        })
        .collect();

    if write_chars.is_empty() {
        eprintln!("No writable characteristics found on this device.");
        return Ok(());
    }

    // User selects Write Characteristic
    println!("\nAvailable Write Characteristics:");
    for (i, c) in write_chars.iter().enumerate() {
        println!("[{}] UUID: {}", i, c.uuid);
    }
    let w_index: usize = get_user_input("Select Write Characteristic index: ")
        .trim()
        .parse()?;
    let write_char = write_chars[w_index].clone();

    // User selects Notify Characteristic (Optional but recommended for AT commands)
    let mut notify_char = None;
    if !notify_chars.is_empty() {
        println!("\nAvailable Notify/Read Characteristics:");
        for (i, c) in notify_chars.iter().enumerate() {
            println!("[{}] UUID: {}", i, c.uuid);
        }
        let input = get_user_input("Select Notify Characteristic index (or press Enter to skip): ");
        if let Ok(n_index) = input.trim().parse::<usize>() {
            notify_char = Some(notify_chars[n_index].clone());
        }
    }

    // Start listening for notifications if a notify char was selected
    if let Some(nc) = notify_char {
        peripheral.subscribe(&nc).await?;
        let mut notification_stream = peripheral.notifications().await?;

        // Spawn a background task to print incoming data
        tokio::spawn(async move {
            while let Some(data) = notification_stream.next().await {
                // Try to parse as UTF-8, fall back to debug formatting if binary
                let text = String::from_utf8(data.value.clone())
                    .unwrap_or_else(|_| format!("{:?}", data.value));
                print!("\r<RX> {}\n> ", text.trim()); // \r to clear current prompt line
                io::stdout().flush().unwrap();
            }
        });
        println!("Listening for responses...");
    }

    println!("\n--- Terminal Started ---");
    println!("Type your AT command and press Enter. Type 'exit' to quit.");

    loop {
        print!("> ");
        io::stdout().flush()?;
        let mut input = String::new();
        io::stdin().read_line(&mut input)?;

        let cmd = input.trim();
        if cmd.eq_ignore_ascii_case("exit") {
            break;
        }

        // AT commands usually require CR+LF (\r\n) termination
        let full_cmd = format!("{}\r\n", cmd);

        // Determine write type (WithResponse is safer, WithoutResponse is faster)
        let write_type = if write_char.properties.contains(CharPropFlags::WRITE) {
            WriteType::WithResponse
        } else {
            WriteType::WithoutResponse
        };

        if let Err(e) = peripheral
            .write(&write_char, full_cmd.as_bytes(), write_type)
            .await
        {
            eprintln!("Failed to write: {}", e);
        }
    }

    println!("Disconnecting...");
    peripheral.disconnect().await?;
    Ok(())
}

// Helper for synchronous user input
fn get_user_input(prompt: &str) -> String {
    print!("{}", prompt);
    io::stdout().flush().unwrap();
    let mut buffer = String::new();
    io::stdin().read_line(&mut buffer).unwrap();
    buffer
}
