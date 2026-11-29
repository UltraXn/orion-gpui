//! Audio input device enumeration and configuration.

use cpal::traits::{DeviceTrait, HostTrait};
use tracing::{debug, warn};

use crate::error::AudioInError;

/// Human-readable metadata and capabilities of an audio input device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    /// Unique stable identifier or description.
    pub id: String,
    /// Display name of the microphone.
    pub name: String,
    /// Whether this is currently the default system input device.
    pub is_default: bool,
    /// Default hardware sample rate in Hz (e.g. 48000).
    pub default_sample_rate: Option<u32>,
    /// Default hardware channels (e.g. 1 for mono, 2 for stereo).
    pub default_channels: Option<u16>,
}

/// Enumerates all available audio input devices on the system.
///
/// Returns an empty list or typed error if no devices or host are available,
/// guaranteeing that headless/no-mic environments never panic.
pub fn list_input_devices() -> Result<Vec<AudioDeviceInfo>, AudioInError> {
    let host = cpal::default_host();
    let devices = match host.input_devices() {
        Ok(devs) => devs,
        Err(err) => {
            warn!("Failed to query audio input devices: {err}");
            return Err(AudioInError::DevicesError(err.to_string()));
        }
    };

    let default_id = host
        .default_input_device()
        .and_then(|d| d.id().ok().map(|id| format!("{id:?}")));

    let mut result = Vec::new();

    for dev in devices {
        let dev_id_str = match dev.id() {
            Ok(id) => format!("{id:?}"),
            Err(_) => "unknown".to_string(),
        };

        let dev_name = dev
            .description()
            .map(|desc| desc.to_string())
            .unwrap_or_else(|_| dev_id_str.clone());

        let is_default = default_id.as_deref() == Some(&dev_id_str);

        let (sample_rate, channels) = match dev.default_input_config() {
            Ok(cfg) => (Some(cfg.sample_rate()), Some(cfg.channels())),
            Err(e) => {
                debug!("Could not query default config for {dev_name}: {e}");
                (None, None)
            }
        };

        result.push(AudioDeviceInfo {
            id: dev_id_str,
            name: dev_name,
            is_default,
            default_sample_rate: sample_rate,
            default_channels: channels,
        });
    }

    Ok(result)
}

/// Returns the system's default audio input device.
///
/// Returns `Err(AudioInError::NoDefaultDevice)` if no microphone is available.
pub fn get_default_input_device() -> Result<cpal::Device, AudioInError> {
    let host = cpal::default_host();
    host.default_input_device()
        .ok_or(AudioInError::NoDefaultDevice)
}

/// Finds an input device by name or ID substring, or returns the default device if `None`.
pub fn find_input_device(name_or_id: Option<&str>) -> Result<cpal::Device, AudioInError> {
    let host = cpal::default_host();
    let query = match name_or_id {
        Some(q) if !q.trim().is_empty() => q.trim().to_lowercase(),
        _ => return get_default_input_device(),
    };

    let devices = host
        .input_devices()
        .map_err(|e| AudioInError::DevicesError(e.to_string()))?;

    for dev in devices {
        let name = dev
            .description()
            .map(|d| d.to_string().to_lowercase())
            .unwrap_or_default();
        let id_str = dev
            .id()
            .map(|id| format!("{id:?}").to_lowercase())
            .unwrap_or_default();

        if name.contains(&query) || id_str.contains(&query) {
            return Ok(dev);
        }
    }

    Err(AudioInError::DeviceNotFound(query))
}

/// Explicitly selects an input device by name or ID substring.
pub fn select_input_device(name_or_id: &str) -> Result<cpal::Device, AudioInError> {
    find_input_device(Some(name_or_id))
}

/// Queries metadata for the selected device or default device if `None`.
pub fn find_device_info(name_or_id: Option<&str>) -> Result<AudioDeviceInfo, AudioInError> {
    let all = list_input_devices()?;
    match name_or_id {
        Some(q) if !q.trim().is_empty() => {
            let lower = q.trim().to_lowercase();
            all.into_iter()
                .find(|d| {
                    d.name.to_lowercase().contains(&lower) || d.id.to_lowercase().contains(&lower)
                })
                .ok_or(AudioInError::DeviceNotFound(lower))
        }
        _ => all
            .into_iter()
            .find(|d| d.is_default)
            .ok_or(AudioInError::NoDefaultDevice),
    }
}
