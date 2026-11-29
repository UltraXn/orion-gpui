//! Audio output device enumeration and lookup.

use cpal::traits::{DeviceTrait, HostTrait};

use crate::error::AudioOutError;

/// Human-readable metadata and capabilities of an audio output device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOutputDeviceInfo {
    /// Unique stable identifier or description.
    pub id: String,
    /// Display name of the playback device.
    pub name: String,
    /// Whether this is currently the system default output device.
    pub is_default: bool,
    /// Default hardware sample rate in Hz (e.g. 48000).
    pub default_sample_rate: Option<u32>,
    /// Default hardware output channel count (e.g. 2 for stereo).
    pub default_channels: Option<u16>,
}

fn describe_output_device(
    device: &cpal::Device,
    default_id: Option<&str>,
) -> AudioOutputDeviceInfo {
    let id = device
        .id()
        .map(|id| format!("{id:?}"))
        .unwrap_or_else(|_| "unknown".to_string());
    let name = device
        .description()
        .map(|d| d.name().to_string())
        .unwrap_or_else(|_| id.clone());
    let is_default = default_id == Some(id.as_str());
    let (default_sample_rate, default_channels) = match device.default_output_config() {
        Ok(cfg) => (Some(cfg.sample_rate()), Some(cfg.channels())),
        Err(_) => (None, None),
    };

    AudioOutputDeviceInfo {
        id,
        name,
        is_default,
        default_sample_rate,
        default_channels,
    }
}

/// Enumerates all available audio output devices without panicking on headless hosts.
pub fn list_output_devices() -> Result<Vec<AudioOutputDeviceInfo>, AudioOutError> {
    let host = cpal::default_host();
    let devices = host
        .output_devices()
        .map_err(|e| AudioOutError::ConfigQueryFailed(e.to_string()))?;
    let default_id = host
        .default_output_device()
        .and_then(|d| d.id().ok().map(|id| format!("{id:?}")));

    Ok(devices
        .map(|dev| describe_output_device(&dev, default_id.as_deref()))
        .collect())
}

/// Resolves an output device by name or ID, or falls back to the system default when `None` or blank.
pub(crate) fn find_output_device(
    device_name: Option<&str>,
) -> Result<(cpal::Device, AudioOutputDeviceInfo), AudioOutError> {
    let host = cpal::default_host();
    let default_id = host
        .default_output_device()
        .and_then(|d| d.id().ok().map(|id| format!("{id:?}")));

    let query = device_name.map(str::trim).filter(|s| !s.is_empty());
    let device = match query {
        Some(target) => host
            .output_devices()
            .map_err(|e| AudioOutError::ConfigQueryFailed(e.to_string()))?
            .find(|d| {
                let name_matches = d
                    .description()
                    .map(|desc| desc.name() == target)
                    .unwrap_or(false);
                let id_matches = d
                    .id()
                    .map(|id| format!("{id:?}") == target)
                    .unwrap_or(false);
                name_matches || id_matches
            })
            .ok_or_else(|| AudioOutError::InvalidConfig(format!("device '{target}' not found")))?,
        None => host
            .default_output_device()
            .ok_or(AudioOutError::NoOutputDevice)?,
    };

    let info = describe_output_device(&device, default_id.as_deref());
    Ok((device, info))
}
