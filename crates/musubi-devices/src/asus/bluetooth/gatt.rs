//! The settings service through the system's Bluetooth: CoreBluetooth on macOS, BlueZ on
//! Linux.

use std::time::Duration;

use btleplug::{
    api::{
        Central as _, Characteristic, Manager as _, Peripheral as _, RetrievePeripheralsOptions,
        WriteType,
    },
    platform::{Manager, Peripheral},
};
use uuid::Uuid;

use super::Service;
use crate::{DeviceError, LinkError};

const REQUESTS: Uuid = Uuid::from_u128(0x0000_fff1_0405_0607_0809_0a0b_0c0d_2b12);
const REPLIES: Uuid = Uuid::from_u128(0x0000_fff2_0405_0607_0809_0a0b_0c0d_2b11);
/// Device Information and Battery: macOS hands out a connected mouse by these, never by
/// its HID service, which the system keeps for itself; BlueZ lists it by them too.
const DEVICE_INFORMATION: Uuid = Uuid::from_u128(0x0000_180a_0000_1000_8000_0080_5f9b_34fb);
const BATTERY: Uuid = Uuid::from_u128(0x0000_180f_0000_1000_8000_0080_5f9b_34fb);
/// Right after start, Bluetooth may not be on yet and lists no mouse.
const LOOKS: u32 = 10;
const LOOK_PAUSE: Duration = Duration::from_millis(300);

fn failed(error: impl std::fmt::Display) -> DeviceError {
    DeviceError::Bluetooth(LinkError::new(error))
}

/// The mouse's settings service over Bluetooth, used one request at a time.
pub struct Gatt {
    runtime: tokio::runtime::Runtime,
    mouse: Peripheral,
    requests: Characteristic,
    replies: Characteristic,
}

impl Gatt {
    /// The connected mouse named `name`, with its settings service.
    pub fn open(name: &str) -> Result<Self, DeviceError> {
        // A worker of its own: the Bluetooth library runs tasks between calls, too.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(failed)?;
        let (mouse, requests, replies) = runtime.block_on(async {
            let manager = Manager::new().await.map_err(failed)?;
            let adapter = manager
                .adapters()
                .await
                .map_err(failed)?
                .into_iter()
                .next()
                .ok_or(DeviceError::NoBluetooth)?;
            let mut mice = Vec::new();
            for _ in 0..LOOKS {
                for mouse in adapter
                    .retrieve_peripherals(RetrievePeripheralsOptions {
                        services: Some(vec![DEVICE_INFORMATION, BATTERY]),
                        identifiers: None,
                    })
                    .await
                    .map_err(failed)?
                {
                    let local = mouse.properties().await.ok().flatten();
                    if local
                        .and_then(|properties| properties.local_name)
                        .as_deref()
                        == Some(name)
                    {
                        mice.push(mouse);
                    }
                }
                if !mice.is_empty() {
                    break;
                }
                tokio::time::sleep(LOOK_PAUSE).await;
            }
            for mouse in mice {
                mouse.connect().await.map_err(failed)?;
                mouse.discover_services().await.map_err(failed)?;
                let characteristics = mouse.characteristics();
                let find = |uuid: Uuid| {
                    characteristics
                        .iter()
                        .find(|characteristic| characteristic.uuid == uuid)
                        .cloned()
                };
                if let (Some(requests), Some(replies)) = (find(REQUESTS), find(REPLIES)) {
                    return Ok((mouse, requests, replies));
                }
            }
            Err(DeviceError::NoBluetoothService(name.to_owned()))
        })?;
        Ok(Self {
            runtime,
            mouse,
            requests,
            replies,
        })
    }
}

impl Service for Gatt {
    fn request(&self, bytes: &[u8]) -> Result<(), LinkError> {
        self.runtime
            .block_on(
                self.mouse
                    .write(&self.requests, bytes, WriteType::WithResponse),
            )
            .map_err(LinkError::new)
    }

    fn reply(&self) -> Result<Vec<u8>, LinkError> {
        self.runtime
            .block_on(self.mouse.read(&self.replies))
            .map_err(LinkError::new)
    }
}
