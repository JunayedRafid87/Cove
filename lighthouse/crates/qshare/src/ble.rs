//! Bluetooth, only to notice phones that look for devices and to call those that hide. Everything also works without it, only that
//! a phone then has to show itself by hand.
#[cfg(windows)]
mod win {
    use windows::core::{Result, GUID};
    use windows::Devices::Bluetooth::Advertisement::*;
    use windows::Devices::Bluetooth::GenericAttributeProfile::*;
    use windows::Foundation::TypedEventHandler;
    use windows::Storage::Streams::{DataWriter, IBuffer};

    /// Quick Share's number among the Bluetooth services.
    const ID: u16 = 0xFE2C;
    /// What rquickshare found out that a sending device says.
    const SENDING: [u8; 24] = [252, 18, 142, 1, 66, 0, 0, 0, 0, 0, 0, 0, 0, 0, 191, 45, 91, 160, 225, 216, 117, 36, 202, 0];

    fn buffer(b: &[u8]) -> Result<IBuffer> {
        let w = DataWriter::new()?;
        w.WriteBytes(b)?;
        w.DetachBuffer()
    }

    pub struct Watch(BluetoothLEAdvertisementWatcher);
    impl Watch {
        pub fn start(heard: impl Fn() + Send + Sync + 'static) -> Option<Watch> {
            (|| {
                let w = BluetoothLEAdvertisementWatcher::new()?;
                w.SetScanningMode(BluetoothLEScanningMode::Passive)?;
                // Service data (0x16) that begins with our number.
                let p = BluetoothLEAdvertisementBytePattern::Create(0x16, 0, &buffer(&ID.to_le_bytes())?)?;
                w.AdvertisementFilter()?.BytePatterns()?.Append(&p)?;
                w.Received(&TypedEventHandler::new(move |_, _| {
                    heard();
                    Ok(())
                }))?;
                w.Start()?;
                Ok::<_, windows::core::Error>(Watch(w))
            })()
            .inspect_err(|e| warn!("quick share: Bluetooth cannot be listened to: {e}"))
            .ok()
        }
    }
    impl Drop for Watch {
        fn drop(&mut self) {
            let _ = self.0.Stop();
        }
    }

    /// Programs may not advertise service data by themselves, only along with a service of theirs; so there is one, with nothing in it.
    pub struct Call(std::sync::mpsc::Sender<()>);
    impl Call {
        pub fn start() -> Call {
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            // Asking Windows for the service takes a while.
            std::thread::spawn(move || {
                let r = (|| {
                    let id = GUID::from_u128(0x0000_0000_0000_1000_8000_0080_5f9b_34fb | (ID as u128) << 96);
                    let s = GattServiceProvider::CreateAsync(id)?.join()?.ServiceProvider()?;
                    let p = GattServiceProviderAdvertisingParameters::new()?;
                    p.SetIsConnectable(false)?;
                    p.SetIsDiscoverable(true)?;
                    p.SetServiceData(&buffer(&SENDING)?)?;
                    s.StartAdvertisingWithParameters(&p)?;
                    Ok::<_, windows::core::Error>(s)
                })();
                match r {
                    Ok(s) => {
                        let _ = rx.recv();
                        info!("quick share: called over Bluetooth, {:?}", s.AdvertisementStatus());
                        let _ = s.StopAdvertising();
                    }
                    Err(e) => warn!("quick share: phones cannot be called over Bluetooth: {e}"),
                }
            });
            Call(tx)
        }
    }
    impl Drop for Call {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }
}
#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
pub struct Watch;
#[cfg(not(windows))]
impl Watch {
    pub fn start(_: impl Fn() + Send + Sync + 'static) -> Option<Watch> {
        None
    }
}
#[cfg(not(windows))]
pub struct Call;
#[cfg(not(windows))]
impl Call {
    pub fn start() -> Call {
        Call
    }
}
