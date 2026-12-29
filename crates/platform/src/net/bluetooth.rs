use super::Bluetooth;
use std::time::Instant;
use windows::core::*;
use windows::Devices::Bluetooth::*;
use windows::Win32::Devices::Properties::DEVPKEY_Device_ContainerId;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::System::Com::{StructuredStorage::PropVariantToGUID, *};

// A successful request only means the driver accepted it. Trust the next device snapshot.
pub(super) fn update(fresh: &mut [Bluetooth], previous: &[Bluetooth], now: Instant) {
    for d in fresh.iter_mut().filter(|d| !d.connected) {
        if let Some(old) = previous.iter().find(|old| old.id == d.id) {
            d.connecting_until = old.connecting_until.filter(|until| *until > now);
            d.failed = old.failed || old.connecting_until.is_some_and(|until| until <= now);
        }
    }
}

pub(super) fn connect(d: &Bluetooth) -> Result<()> {
    if let Some(container) = d.container {
        // Stereo and hands-free profiles may use different filters.
        let mut accepted = false;
        for filter in audio_filters(container).unwrap_or_default() {
            accepted |= reconnect(&filter).is_ok();
        }
        if accepted {
            return Ok(());
        }
    }
    // For peripherals without an audio driver, ask the remote device for its services.
    let id = HSTRING::from(&d.id);
    if d.low_energy {
        BluetoothLEDevice::FromIdAsync(&id)?.join()?.GetGattServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)?.join()?;
    } else {
        BluetoothDevice::FromIdAsync(&id)?.join()?.GetRfcommServicesWithCacheModeAsync(BluetoothCacheMode::Uncached)?.join()?;
    }
    Ok(())
}

fn audio_filters(container: GUID) -> Result<Vec<IMMDevice>> {
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoints = enumerator.EnumAudioEndpoints(eAll, DEVICE_STATE(DEVICE_STATE_UNPLUGGED.0 | DEVICE_STATE_ACTIVE.0))?;
        let mut filters = Vec::new();
        for i in 0..endpoints.GetCount()? {
            let Ok(endpoint) = endpoints.Item(i) else { continue };
            if let Ok(filter) = audio_filter(&enumerator, &endpoint, container) {
                filters.push(filter);
            }
        }
        Ok(filters)
    }
}

// The reconnect property lives on the adapter behind the endpoint's first connector.
fn audio_filter(enumerator: &IMMDeviceEnumerator, endpoint: &IMMDevice, container: GUID) -> Result<IMMDevice> {
    unsafe {
        let topology: IDeviceTopology = endpoint.Activate(CLSCTX_ALL, None)?;
        let id = crate::util::take(topology.GetConnector(0)?.GetDeviceIdConnectedTo()?);
        let filter = enumerator.GetDevice(&HSTRING::from(id))?;
        let key = PROPERTYKEY { fmtid: DEVPKEY_Device_ContainerId.fmtid, pid: DEVPKEY_Device_ContainerId.pid };
        let value = filter.OpenPropertyStore(STGM_READ)?.GetValue(&key)?;
        if PropVariantToGUID(&value)? != container {
            return Err(Error::empty());
        }
        Ok(filter)
    }
}

fn reconnect(filter: &IMMDevice) -> Result<()> {
    let mut property = KSIDENTIFIER::default();
    property.Anonymous.Anonymous = KSIDENTIFIER_0_0 { Set: KSPROPSETID_BtAudio, Id: KSPROPERTY_ONESHOT_RECONNECT.0 as u32, Flags: KSPROPERTY_TYPE_GET };
    unsafe {
        let control: IKsControl = filter.Activate(CLSCTX_ALL, None)?;
        control.KsProperty(&property, size_of::<KSIDENTIFIER>() as u32, std::ptr::null_mut(), 0, &mut 0)
    }
}
