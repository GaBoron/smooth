//! Windows reports one counter per process and GPU engine.
use std::collections::HashMap;
use windows::core::{w, PCWSTR};
use windows::Win32::System::Performance::*;

#[derive(Default)]
pub struct GpuSampler {
    pub by_pid: HashMap<u32, Vec<(usize, f32)>>,
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

impl Drop for GpuSampler {
    fn drop(&mut self) {
        if !self.query.is_invalid() {
            unsafe { PdhCloseQuery(self.query) };
        }
    }
}

impl GpuSampler {
    pub fn sample(&mut self) -> Option<f32> {
        self.by_pid.clear();
        unsafe {
            if self.query.is_invalid() {
                let mut next = Self::default();
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut next.query) != 0 || PdhAddEnglishCounterW(next.query, w!(r"\GPU Engine(*)\Utilization Percentage"), 0, &mut next.counter) != 0 {
                    return None;
                }
                *self = next;
                // Rate counters need two observations.
                PdhCollectQueryData(self.query);
                return None;
            }
            if PdhCollectQueryData(self.query) != 0 {
                *self = Self::default();
                return None;
            }
            let (mut bytes, mut count) = (0, 0);
            if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, None) != PDH_MORE_DATA || bytes == 0 {
                return None;
            }
            // PDH places the UTF-16 instance names after the aligned array in the same buffer.
            let mut items = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>())];
            if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut bytes, &mut count, Some(items.as_mut_ptr())) != 0 {
                return None;
            }
            let readings = items.iter().take(count as usize).filter_map(|item| {
                let value = item.FmtValue;
                if item.szName.is_null() || !matches!(value.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA) {
                    return None;
                }
                Some((item.szName.to_string().ok()?, value.Anonymous.doubleValue))
            });
            busiest(readings, &mut self.by_pid)
        }
    }
}

pub(super) fn busiest(readings: impl Iterator<Item = (String, f64)>, by_pid: &mut HashMap<u32, Vec<(usize, f32)>>) -> Option<f32> {
    let mut engines = HashMap::new();
    for (name, usage) in readings {
        // Strip only the PID. Keep adapter, physical device and engine distinct.
        let Some((prefix, engine)) = name.split_once("_luid_") else { continue };
        let Some(pid) = prefix.strip_prefix("pid_").and_then(|p| p.parse::<u32>().ok()) else { continue };
        if !usage.is_finite() || usage < 0.0 {
            continue;
        }
        let next = engines.len();
        let (index, total) = engines.entry(engine.to_owned()).or_insert((next, 0.0));
        *total += usage;
        if usage > 0.0 {
            by_pid.entry(pid).or_default().push((*index, (usage / 100.0) as f32));
        }
    }
    engines.into_values().map(|(_, total)| total).reduce(f64::max).map(|v| (v.min(100.0) / 100.0) as f32)
}
