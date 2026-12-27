//! IOKit / CoreFoundation FFI: battery registry properties and NVMe SMART.
//! Everything is read in-process; nothing is spawned.
//!
//! SMART note: the NVMe SMART log is *not* a registry property. It is served by the
//! system plug-in `NVMeSMARTLib.plugin` (inside IONVMeFamily.kext), which every Mac ships
//! with. We load it with IOCreatePlugInInterfaceForService, the same route smartmontools uses.

#![allow(non_camel_case_types, non_upper_case_globals)]

use crate::models::{BatteryTelemetry, SmartLog, SsdTelemetry};
use core_foundation_sys::array::{CFArrayGetCount, CFArrayGetTypeID, CFArrayGetValueAtIndex, CFArrayRef};
use core_foundation_sys::base::{kCFAllocatorDefault, CFGetTypeID, CFRelease, CFTypeRef};
use core_foundation_sys::data::{CFDataGetBytePtr, CFDataGetLength, CFDataGetTypeID, CFDataRef};
use core_foundation_sys::dictionary::{
    CFDictionaryGetCount, CFDictionaryGetKeysAndValues, CFDictionaryGetTypeID, CFDictionaryRef,
    CFMutableDictionaryRef,
};
use core_foundation_sys::number::{
    kCFNumberFloat64Type, kCFNumberSInt64Type, CFBooleanGetTypeID, CFBooleanGetValue, CFBooleanRef,
    CFNumberGetTypeID, CFNumberGetValue, CFNumberIsFloatType, CFNumberRef,
};
use core_foundation_sys::string::{
    kCFStringEncodingUTF8, CFStringGetCString, CFStringGetLength, CFStringGetMaximumSizeForEncoding,
    CFStringGetTypeID, CFStringRef,
};
use core_foundation_sys::uuid::{CFUUIDBytes, CFUUIDGetConstantUUIDWithBytes, CFUUIDGetUUIDBytes, CFUUIDRef};
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void, CStr};

type kern_return_t = i32;
type mach_port_t = u32;
type io_object_t = mach_port_t;
type io_iterator_t = io_object_t;
type io_registry_entry_t = io_object_t;
const KERN_SUCCESS: kern_return_t = 0;
const kIOMainPortDefault: mach_port_t = 0;

#[repr(C)]
struct IOCFPlugInInterface {
    _reserved: *mut c_void,
    query_interface: unsafe extern "C" fn(*mut c_void, CFUUIDBytes, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "C" fn(*mut c_void) -> u32,
    release: unsafe extern "C" fn(*mut c_void) -> u32,
    // version/revision/Probe/Start/Stop follow; never touched.
}

/// Layout of IONVMeSMARTInterface (NVMeSMARTLib.plugin), as used by smartmontools' os_darwin.
#[repr(C)]
struct IONVMeSMARTInterface {
    _reserved: *mut c_void,
    query_interface: unsafe extern "C" fn(*mut c_void, CFUUIDBytes, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "C" fn(*mut c_void) -> u32,
    release: unsafe extern "C" fn(*mut c_void) -> u32,
    version: u16,
    revision: u16,
    smart_read_data: unsafe extern "C" fn(*mut c_void, *mut u8) -> kern_return_t,
    get_identify_data: unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> kern_return_t,
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFMutableDictionaryRef;
    fn IOServiceGetMatchingServices(main: mach_port_t, matching: CFDictionaryRef, it: *mut io_iterator_t) -> kern_return_t;
    fn IOIteratorNext(it: io_iterator_t) -> io_object_t;
    fn IOObjectRelease(o: io_object_t) -> kern_return_t;
    fn IOObjectGetClass(o: io_object_t, name: *mut c_char) -> kern_return_t;
    fn IORegistryEntryCreateCFProperties(
        entry: io_registry_entry_t,
        props: *mut CFMutableDictionaryRef,
        alloc: *const c_void,
        options: u32,
    ) -> kern_return_t;
    fn IORegistryEntryGetParentEntry(entry: io_registry_entry_t, plane: *const c_char, parent: *mut io_registry_entry_t) -> kern_return_t;
    fn IOCreatePlugInInterfaceForService(
        service: io_object_t,
        plugin_type: CFUUIDRef,
        interface_type: CFUUIDRef,
        the_interface: *mut *mut *mut IOCFPlugInInterface,
        the_score: *mut i32,
    ) -> kern_return_t;
    fn IODestroyPlugInInterface(interface: *mut *mut IOCFPlugInInterface) -> kern_return_t;
    fn IOServiceGetMatchingService(main: mach_port_t, matching: CFDictionaryRef) -> io_object_t;
    fn IOServiceOpen(service: io_object_t, owning_task: mach_port_t, kind: u32, connect: *mut io_object_t) -> kern_return_t;
    fn IOServiceClose(connect: io_object_t) -> kern_return_t;
    fn IOConnectCallStructMethod(
        connect: io_object_t,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> kern_return_t;
}

extern "C" {
    static mach_task_self_: mach_port_t;
}

// ---------- CF -> plain Rust values ----------

/// A CoreFoundation property-list value, copied out of CF memory.
#[derive(Debug, Clone, PartialEq)]
pub enum Cf {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Data(Vec<u8>),
    Array(Vec<Cf>),
    Dict(BTreeMap<String, Cf>),
    Other,
}

impl Cf {
    pub fn get(&self, key: &str) -> Option<&Cf> {
        match self {
            Cf::Dict(m) => m.get(key),
            _ => None,
        }
    }
    pub fn i64(&self) -> Option<i64> {
        match *self {
            Cf::Int(v) => Some(v),
            Cf::Float(v) => Some(v as i64),
            Cf::Bool(b) => Some(b as i64),
            _ => None,
        }
    }
    pub fn bool(&self) -> Option<bool> {
        match *self {
            Cf::Bool(b) => Some(b),
            Cf::Int(v) => Some(v != 0),
            _ => None,
        }
    }
    pub fn str(&self) -> Option<String> {
        match self {
            Cf::Str(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
            // Some firmware publishes strings as NUL-padded data.
            Cf::Data(d) => {
                let s: String = d.iter().take_while(|&&b| b != 0).map(|&b| b as char).collect();
                Some(s.trim().to_string()).filter(|s| !s.is_empty())
            }
            _ => None,
        }
    }
    /// A number or an array of numbers, as a list.
    pub fn ints(&self) -> Vec<i64> {
        match self {
            Cf::Array(a) => a.iter().filter_map(Cf::i64).collect(),
            other => other.i64().into_iter().collect(),
        }
    }
}

unsafe fn cf_string(s: CFStringRef) -> String {
    let len = CFStringGetLength(s);
    let cap = CFStringGetMaximumSizeForEncoding(len, kCFStringEncodingUTF8) + 1;
    let mut buf = vec![0 as c_char; cap.max(1) as usize];
    if CFStringGetCString(s, buf.as_mut_ptr(), cap, kCFStringEncodingUTF8) == 0 {
        return String::new();
    }
    CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
}

/// SAFETY: `v` must be a valid CF object (not retained by this call).
unsafe fn cf_to_value(v: CFTypeRef) -> Cf {
    if v.is_null() {
        return Cf::Other;
    }
    let t = CFGetTypeID(v);
    if t == CFNumberGetTypeID() {
        let n = v as CFNumberRef;
        if CFNumberIsFloatType(n) != 0 {
            let mut f = 0f64;
            CFNumberGetValue(n, kCFNumberFloat64Type, (&mut f as *mut f64).cast());
            Cf::Float(f)
        } else {
            // Signed 64-bit: Amperage/InstantAmperage/BatteryPower are negative while discharging.
            let mut i = 0i64;
            CFNumberGetValue(n, kCFNumberSInt64Type, (&mut i as *mut i64).cast());
            Cf::Int(i)
        }
    } else if t == CFBooleanGetTypeID() {
        Cf::Bool(CFBooleanGetValue(v as CFBooleanRef))
    } else if t == CFStringGetTypeID() {
        Cf::Str(cf_string(v as CFStringRef))
    } else if t == CFDataGetTypeID() {
        let d = v as CFDataRef;
        let len = CFDataGetLength(d) as usize;
        let p = CFDataGetBytePtr(d);
        Cf::Data(if p.is_null() { vec![] } else { std::slice::from_raw_parts(p, len).to_vec() })
    } else if t == CFArrayGetTypeID() {
        let a = v as CFArrayRef;
        Cf::Array((0..CFArrayGetCount(a)).map(|i| cf_to_value(CFArrayGetValueAtIndex(a, i))).collect())
    } else if t == CFDictionaryGetTypeID() {
        let d = v as CFDictionaryRef;
        let n = CFDictionaryGetCount(d) as usize;
        let mut keys = vec![std::ptr::null(); n];
        let mut vals = vec![std::ptr::null(); n];
        CFDictionaryGetKeysAndValues(d, keys.as_mut_ptr(), vals.as_mut_ptr());
        let mut m = BTreeMap::new();
        for (k, val) in keys.into_iter().zip(vals) {
            if CFGetTypeID(k) == CFStringGetTypeID() {
                m.insert(cf_string(k as CFStringRef), cf_to_value(val));
            }
        }
        Cf::Dict(m)
    } else {
        Cf::Other
    }
}

// ---------- registry helpers ----------

fn class_name(o: io_object_t) -> Option<String> {
    let mut buf = [0 as c_char; 128];
    // SAFETY: io_name_t is 128 bytes.
    let kr = unsafe { IOObjectGetClass(o, buf.as_mut_ptr()) };
    (kr == KERN_SUCCESS).then(|| unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned())
}

fn properties(o: io_object_t) -> Option<Cf> {
    let mut dict: CFMutableDictionaryRef = std::ptr::null_mut();
    // SAFETY: on success we own `dict` and release it after copying.
    unsafe {
        if IORegistryEntryCreateCFProperties(o, &mut dict, kCFAllocatorDefault as *const c_void, 0) != KERN_SUCCESS || dict.is_null() {
            return None;
        }
        let v = cf_to_value(dict as CFTypeRef);
        CFRelease(dict as CFTypeRef);
        Some(v)
    }
}

/// All registry objects of (a subclass of) `class`. Caller releases each.
fn services(class: &str) -> Vec<io_object_t> {
    let name = std::ffi::CString::new(class).unwrap();
    let mut out = vec![];
    // SAFETY: IOServiceGetMatchingServices consumes the matching dictionary.
    unsafe {
        let matching = IOServiceMatching(name.as_ptr());
        if matching.is_null() {
            return out;
        }
        let mut it: io_iterator_t = 0;
        if IOServiceGetMatchingServices(kIOMainPortDefault, matching as CFDictionaryRef, &mut it) != KERN_SUCCESS {
            return out;
        }
        loop {
            let o = IOIteratorNext(it);
            if o == 0 {
                break;
            }
            out.push(o);
        }
        IOObjectRelease(it);
    }
    out
}

fn release_all(objs: Vec<io_object_t>) {
    for o in objs {
        unsafe { IOObjectRelease(o) };
    }
}

// ---------- battery ----------

/// Only "board-id" is copied out of IOPlatformExpertDevice (it also holds the Mac's serial, which we never keep).
pub fn read_board_id() -> Option<String> {
    let objs = services("IOPlatformExpertDevice");
    let id = objs.first().and_then(|&o| properties(o)).and_then(|p| p.get("board-id").and_then(Cf::str));
    release_all(objs);
    id
}

pub fn read_battery() -> BatteryTelemetry {
    let mut props: Vec<(String, Cf)> = vec![];
    for class in ["AppleSmartBattery", "AppleSmartBatteryPack"] {
        let objs = services(class);
        if let Some(&o) = objs.first() {
            if let Some(p) = properties(o) {
                props.push((class_name(o).unwrap_or_else(|| class.into()), p));
            }
        }
        release_all(objs);
    }
    battery_from_props(&props)
}

/// Pure mapping from registry dictionaries to telemetry (first dictionary wins per key).
pub fn battery_from_props(props: &[(String, Cf)]) -> BatteryTelemetry {
    let Some((class, _)) = props.first() else {
        return BatteryTelemetry::default();
    };
    let top = |k: &str| props.iter().find_map(|(_, p)| p.get(k));
    let bd = |k: &str| props.iter().find_map(|(_, p)| p.get("BatteryData").and_then(|b| b.get(k)));
    let any = |k: &str| top(k).or_else(|| bd(k));
    let int = |k: &str| any(k).and_then(Cf::i64);
    let lifetime = |k: &str| {
        props.iter().find_map(|(_, p)| p.get("BatteryData").and_then(|b| b.get("LifetimeData")).and_then(|l| l.get(k)))
    };

    BatteryTelemetry {
        present: top("BatteryInstalled").and_then(Cf::bool).unwrap_or(true),
        serial: any("Serial").and_then(Cf::str),
        manufacturer: any("Manufacturer").and_then(Cf::str),
        device_name: any("DeviceName").and_then(Cf::str),
        firmware_version: any("FirmwareVersion").and_then(|v| v.str().or_else(|| v.i64().map(|i| format!("{i:#x}")))),
        cycle_count: int("CycleCount"),
        design_capacity: int("DesignCapacity"),
        max_capacity: top("MaxCapacity").and_then(Cf::i64),
        raw_max_capacity: int("AppleRawMaxCapacity"),
        nominal_charge_capacity: int("NominalChargeCapacity"),
        full_charge_capacity: int("FullChargeCapacity"),
        raw_current_capacity: int("AppleRawCurrentCapacity"),
        current_capacity: top("CurrentCapacity").and_then(Cf::i64),
        manufacture_date_raw: int("ManufactureDate"),
        voltage_mv: top("Voltage").or_else(|| top("AppleRawBatteryVoltage")).and_then(Cf::i64),
        amperage_ma: top("Amperage").and_then(Cf::i64),
        instant_amperage_ma: top("InstantAmperage").and_then(Cf::i64),
        battery_power_mw: int("BatteryPower"),
        temperature_raw: top("Temperature").and_then(Cf::i64),
        virtual_temperature_raw: top("VirtualTemperature").and_then(Cf::i64),
        external_connected: top("ExternalConnected").and_then(Cf::bool),
        is_charging: top("IsCharging").and_then(Cf::bool),
        avg_time_to_empty_min: top("AvgTimeToEmpty").and_then(Cf::i64),
        avg_time_to_full_min: top("AvgTimeToFull").and_then(Cf::i64),
        permanent_failure_status: int("PermanentFailureStatus"),
        total_operating_time_h: lifetime("TotalOperatingTime").or_else(|| any("TotalOperatingTime")).and_then(Cf::i64),
        qmax: bd("Qmax").map(Cf::ints).unwrap_or_default(),
        cell_voltage_mv: bd("CellVoltage").map(Cf::ints).unwrap_or_default(),
        weighted_ra: bd("WeightedRa").map(Cf::ints).unwrap_or_default(),
        smc_temps_c: vec![],
        source_class: Some(class.clone()),
    }
}

// ---------- NVMe ----------

const NVME_SMART_USERCLIENT_TYPE: [u8; 16] = [
    0xAA, 0x0F, 0xA6, 0xF9, 0xC2, 0xD6, 0x45, 0x7F, 0xB1, 0x0B, 0x59, 0xA1, 0x32, 0x53, 0x29, 0x2F,
];
const NVME_SMART_INTERFACE: [u8; 16] = [
    0xCC, 0xD1, 0xDB, 0x19, 0xFD, 0x9A, 0x4D, 0xAF, 0xBF, 0x95, 0x12, 0x45, 0x4B, 0x23, 0x0A, 0xB6,
];
const CF_PLUGIN_INTERFACE: [u8; 16] = [
    0xC2, 0x44, 0xE8, 0x58, 0x10, 0x9C, 0x11, 0xD4, 0x91, 0xD4, 0x00, 0x50, 0xE4, 0xC6, 0x42, 0x6F,
];

unsafe fn uuid(b: [u8; 16]) -> CFUUIDRef {
    CFUUIDGetConstantUUIDWithBytes(
        std::ptr::null(), b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15],
    )
}

const kIOReturnExclusiveAccess: kern_return_t = 0xe00002be_u32 as i32;
static SMART_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The SMART user client is exclusive: serialise our own reads and briefly wait out other apps.
fn read_smart(service: io_object_t) -> Result<[u8; 512], String> {
    let _guard = SMART_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for _ in 0..5 {
        match read_smart_once(service) {
            Err(kr) if kr == kIOReturnExclusiveAccess => std::thread::sleep(std::time::Duration::from_millis(200)),
            other => return other.map_err(|kr| format!("NVMe SMART read failed (IOReturn {kr:#x})")),
        }
    }
    Err("NVMe SMART is in use by another app (e.g. a disk utility); try Refresh again.".into())
}

fn read_smart_once(service: io_object_t) -> Result<[u8; 512], kern_return_t> {
    // SAFETY: standard CFPlugIn COM dance; every acquired interface is released.
    unsafe {
        let mut plugin: *mut *mut IOCFPlugInInterface = std::ptr::null_mut();
        let mut score = 0i32;
        let kr = IOCreatePlugInInterfaceForService(
            service,
            uuid(NVME_SMART_USERCLIENT_TYPE),
            uuid(CF_PLUGIN_INTERFACE),
            &mut plugin,
            &mut score,
        );
        if kr != KERN_SUCCESS || plugin.is_null() {
            return Err(if kr == KERN_SUCCESS { -1 } else { kr });
        }
        let mut smart: *mut *mut IONVMeSMARTInterface = std::ptr::null_mut();
        let hr = ((**plugin).query_interface)(
            plugin.cast(),
            CFUUIDGetUUIDBytes(uuid(NVME_SMART_INTERFACE)),
            (&mut smart as *mut *mut *mut IONVMeSMARTInterface).cast(),
        );
        let result = if hr != 0 || smart.is_null() {
            Err(if hr == 0 { -1 } else { hr })
        } else {
            let mut buf = [0u8; 512];
            let kr = ((**smart).smart_read_data)(smart.cast(), buf.as_mut_ptr());
            ((**smart).release)(smart.cast());
            if kr == KERN_SUCCESS { Ok(buf) } else { Err(kr) }
        };
        IODestroyPlugInInterface(plugin);
        result
    }
}

fn u128_le(b: &[u8]) -> u128 {
    u128::from_le_bytes(b[..16].try_into().unwrap())
}

/// Decode the NVMe SMART / Health log page (NVMe base spec 1.4, figure 194).
pub fn parse_smart_log(b: &[u8; 512]) -> SmartLog {
    SmartLog {
        critical_warning: b[0],
        temperature_c: u16::from_le_bytes([b[1], b[2]]) as i32 - 273,
        available_spare_pct: b[3],
        available_spare_threshold_pct: b[4],
        percentage_used: b[5],
        data_units_read: u128_le(&b[32..48]),
        data_units_written: u128_le(&b[48..64]),
        power_cycles: u128_le(&b[112..128]),
        power_on_hours: u128_le(&b[128..144]),
        unsafe_shutdowns: u128_le(&b[144..160]),
        media_errors: u128_le(&b[160..176]),
    }
}

pub fn read_ssd() -> SsdTelemetry {
    let devices = services("IONVMeBlockStorageDevice");
    let mut best: Option<SsdTelemetry> = None;
    for &dev in &devices {
        let props = properties(dev);
        let internal = props
            .as_ref()
            .and_then(|p| p.get("Protocol Characteristics"))
            .and_then(|p| p.get("Physical Interconnect Location"))
            .and_then(Cf::str)
            .map_or(true, |l| l == "Internal");
        let mut t = SsdTelemetry { present: true, ..Default::default() };
        // The controller (IONVMeController / AppleANS*Controller) is the parent in the IOService plane.
        let mut parent: io_registry_entry_t = 0;
        let plane = c"IOService";
        if unsafe { IORegistryEntryGetParentEntry(dev, plane.as_ptr(), &mut parent) } == KERN_SUCCESS {
            t.controller_class = class_name(parent);
            if let Some(cp) = properties(parent) {
                t.model = cp.get("Model Number").and_then(Cf::str);
                t.firmware = cp.get("Firmware Revision").and_then(Cf::str);
            }
            unsafe { IOObjectRelease(parent) };
        }
        let dc = props.as_ref().and_then(|p| p.get("Device Characteristics"));
        t.model = t.model.or_else(|| dc.and_then(|d| d.get("Product Name")).and_then(Cf::str));
        t.firmware = t.firmware.or_else(|| dc.and_then(|d| d.get("Product Revision Level")).and_then(Cf::str));
        match read_smart(dev) {
            Ok(buf) => t.smart = Some(parse_smart_log(&buf)),
            Err(e) => t.smart_error = Some(e),
        }
        if internal {
            best = Some(t);
            break;
        }
        best.get_or_insert(t);
    }
    release_all(devices);
    best.unwrap_or_else(|| SsdTelemetry {
        smart_error: Some("No NVMe storage device in the I/O Registry".into()),
        ..Default::default()
    })
}

// ---------- SMC battery temperature sensors ----------
// The gauge's own "Temperature" key has no documented unit, so we also read the SMC's
// battery thermistors (TB0T..TB3T), whose values carry their own type (sp78 / flt).

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SmcVers { major: u8, minor: u8, build: u8, reserved: u8, release: u16 }
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SmcPLimit { version: u16, length: u16, cpu: u32, gpu: u32, mem: u32 }
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SmcKeyInfo { data_size: u32, data_type: u32, attributes: u8 }
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct SmcKeyData {
    key: u32,
    vers: SmcVers,
    plimit: SmcPLimit,
    info: SmcKeyInfo,
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}
const SMC_CMD_READ_BYTES: u8 = 5;
const SMC_CMD_READ_KEYINFO: u8 = 9;
const SMC_SELECTOR: u32 = 2;

/// Decode an SMC value by its 4-char type code.
pub fn smc_decode(kind: &[u8; 4], b: &[u8]) -> Option<f64> {
    match kind {
        b"sp78" if b.len() >= 2 => Some(i16::from_be_bytes([b[0], b[1]]) as f64 / 256.0),
        b"flt " if b.len() >= 4 => Some(f32::from_le_bytes(b[..4].try_into().ok()?) as f64),
        b"fpe2" if b.len() >= 2 => Some(u16::from_be_bytes([b[0], b[1]]) as f64 / 4.0),
        b"ui8 " if !b.is_empty() => Some(b[0] as f64),
        _ => None,
    }
}

/// Read SMC keys; None for keys this Mac lacks. All None when the SMC is unreachable.
pub fn smc_read(keys: &[&[u8; 4]]) -> Vec<Option<f64>> {
    let mut out = vec![None; keys.len()];
    // SAFETY: plain IOKit user-client calls with a fixed-size, C-layout struct.
    unsafe {
        let svc = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching(c"AppleSMC".as_ptr()) as CFDictionaryRef);
        if svc == 0 {
            return out;
        }
        let mut conn: io_object_t = 0;
        let kr = IOServiceOpen(svc, mach_task_self_, 0, &mut conn);
        IOObjectRelease(svc);
        if kr != KERN_SUCCESS {
            return out;
        }
        let call = |input: &SmcKeyData| -> Option<SmcKeyData> {
            let mut o = SmcKeyData::default();
            let mut n = std::mem::size_of::<SmcKeyData>();
            let kr = IOConnectCallStructMethod(
                conn, SMC_SELECTOR, (input as *const SmcKeyData).cast(), n, (&mut o as *mut SmcKeyData).cast(), &mut n,
            );
            (kr == KERN_SUCCESS && o.result == 0).then_some(o)
        };
        for (slot, key) in out.iter_mut().zip(keys) {
            let mut i = SmcKeyData { key: u32::from_be_bytes(**key), data8: SMC_CMD_READ_KEYINFO, ..Default::default() };
            let Some(info) = call(&i) else { continue };
            i.info.data_size = info.info.data_size;
            i.data8 = SMC_CMD_READ_BYTES;
            let Some(v) = call(&i) else { continue };
            let size = (info.info.data_size as usize).min(32);
            *slot = smc_decode(&info.info.data_type.to_be_bytes(), &v.bytes[..size]);
        }
        IOServiceClose(conn);
    }
    out
}

/// Battery thermistor readings in °C, in key order; empty when the SMC is unreachable.
pub fn read_smc_battery_temps() -> Vec<f64> {
    smc_read(&[b"TB0T", b"TB1T", b"TB2T", b"TB3T"]).into_iter().flatten().filter(|t| (-20.0..=100.0).contains(t)).collect()
}

#[derive(Debug, Default, serde::Serialize)]
pub struct Cooling {
    pub fans_rpm: Vec<f64>,
    /// Hottest CPU die sensor we could read, °C.
    pub cpu_temp_c: Option<f64>,
}

/// Fan speeds and CPU temperature. Intel uses TC0x keys, Apple silicon Tp0x keys.
pub fn cooling() -> Cooling {
    const CPU: [&[u8; 4]; 16] = [
        b"TC0P", b"TC0D", b"TC0E", b"TC0F", b"Tp01", b"Tp05", b"Tp09", b"Tp0D", b"Tp0H", b"Tp0L", b"Tp0P", b"Tp0T", b"Tp0X",
        b"Tp0b", b"Tp0f", b"Tp0j",
    ];
    let n = smc_read(&[b"FNum"])[0].unwrap_or(0.0).clamp(0.0, 4.0) as usize;
    let fan_keys: Vec<[u8; 4]> = (0..n).map(|i| [b'F', b'0' + i as u8, b'A', b'c']).collect();
    Cooling {
        fans_rpm: smc_read(&fan_keys.iter().collect::<Vec<_>>()).into_iter().flatten().collect(),
        cpu_temp_c: smc_read(&CPU).into_iter().flatten().filter(|t| (5.0..=125.0).contains(t)).reduce(f64::max),
    }
}

// ---------- "Test this Mac" facts ----------

#[derive(Debug, Clone, serde::Serialize)]
pub struct Gpu {
    pub name: Option<String>,
    /// Apple silicon publishes its GPU core count; Intel/AMD GPUs don't.
    pub cores: Option<i64>,
}

pub fn gpus() -> Vec<Gpu> {
    let mut out = vec![];
    for (class, apple) in [("AGXAccelerator", true), ("IOPCIDevice", false)] {
        let objs = services(class);
        for p in objs.iter().filter_map(|&o| properties(o)) {
            if apple || p.get("IOName").and_then(Cf::str).as_deref() == Some("display") {
                out.push(Gpu { name: p.get("model").and_then(Cf::str), cores: p.get("gpu-core-count").and_then(Cf::i64) });
            }
        }
        release_all(objs);
    }
    out
}

pub fn any_service(classes: &[&str]) -> bool {
    classes.iter().any(|c| {
        let objs = services(c);
        let found = !objs.is_empty();
        release_all(objs);
        found
    })
}

/// Size in bytes of the largest fixed, whole disk: the internal SSD on a laptop.
pub fn internal_disk_bytes() -> Option<u64> {
    let objs = services("IOMedia");
    let size = objs
        .iter()
        .filter_map(|&o| properties(o))
        .filter(|p| {
            let flag = |k| p.get(k).and_then(Cf::bool);
            flag("Whole") == Some(true) && flag("Removable") != Some(true) && flag("Ejectable") != Some(true)
        })
        .filter_map(|p| p.get("Size").and_then(Cf::i64))
        .max();
    release_all(objs);
    size.map(|s| s as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_log_offsets() {
        let mut b = [0u8; 512];
        b[1..3].copy_from_slice(&(273u16 + 35).to_le_bytes());
        b[3] = 100;
        b[5] = 7;
        b[32..48].copy_from_slice(&123_456u128.to_le_bytes());
        b[48..64].copy_from_slice(&2_000_000u128.to_le_bytes());
        b[128..144].copy_from_slice(&4321u128.to_le_bytes());
        b[144..160].copy_from_slice(&12u128.to_le_bytes());
        let s = parse_smart_log(&b);
        assert_eq!((s.temperature_c, s.available_spare_pct, s.percentage_used), (35, 100, 7));
        assert_eq!((s.data_units_read, s.data_units_written, s.power_on_hours, s.unsafe_shutdowns), (123_456, 2_000_000, 4321, 12));
        assert!((s.tb_written() - 1.024).abs() < 1e-9);
    }

    #[test]
    fn battery_mapping_prefers_top_level_and_reads_nested() {
        let mut bd = BTreeMap::new();
        bd.insert("Qmax".into(), Cf::Array(vec![Cf::Int(6806), Cf::Int(6839), Cf::Int(6818)]));
        bd.insert("CellVoltage".into(), Cf::Array(vec![Cf::Int(4161), Cf::Int(4161), Cf::Int(4163)]));
        bd.insert("DesignCapacity".into(), Cf::Int(9999));
        bd.insert("ManufactureDate".into(), Cf::Int(62887786721843));
        let mut life = BTreeMap::new();
        life.insert("TotalOperatingTime".into(), Cf::Int(46027));
        bd.insert("LifetimeData".into(), Cf::Dict(life));
        let mut top = BTreeMap::new();
        top.insert("DesignCapacity".into(), Cf::Int(7336));
        top.insert("Amperage".into(), Cf::Int(-18));
        top.insert("Serial".into(), Cf::Str("F5D8357AHY1J67VAY".into()));
        top.insert("ExternalConnected".into(), Cf::Bool(true));
        top.insert("BatteryData".into(), Cf::Dict(bd));
        let t = battery_from_props(&[("AppleSmartBattery".into(), Cf::Dict(top))]);
        assert_eq!(t.design_capacity, Some(7336));
        assert_eq!(t.amperage_ma, Some(-18));
        assert_eq!(t.qmax, vec![6806, 6839, 6818]);
        assert_eq!(t.total_operating_time_h, Some(46027));
        assert_eq!(t.manufacture_date_raw, Some(62887786721843));
        assert_eq!(t.external_connected, Some(true));
    }

    #[test]
    fn smc_types() {
        assert_eq!(smc_decode(b"sp78", &[0x1b, 0x00]), Some(27.0));
        assert_eq!(smc_decode(b"sp78", &[0x19, 0xcc]), Some(25.796875));
        assert_eq!(smc_decode(b"flt ", &31.5f32.to_le_bytes()), Some(31.5));
        assert_eq!(smc_decode(b"ui8 ", &[2]), Some(2.0));
        assert_eq!(smc_decode(b"fpe2", &[0x1f, 0x40]), Some(2000.0));
        assert_eq!(smc_decode(b"ui16", &[1, 2]), None);
    }

    #[test]
    fn smc_struct_is_80_bytes() {
        assert_eq!(std::mem::size_of::<SmcKeyData>(), 80);
    }

    #[test]
    fn live_registry_read() {
        if crate::no_real_hardware() {
            return eprintln!("skipped: CI runners are VMs without Mac hardware");
        }
        eprintln!("smc battery temps: {:?}", read_smc_battery_temps());
        if cfg!(target_arch = "x86_64") {
            assert!(read_board_id().is_some_and(|b| b.starts_with("Mac-")));
        }
        let b = read_battery();
        if b.source_class.is_some() {
            assert!(b.design_capacity.unwrap_or(0) > 1000, "{b:?}");
            assert!(b.cycle_count.is_some());
        }
        let s = read_ssd();
        eprintln!("ssd: {s:?}");
        assert!(s.present, "{s:?}");
    }
}
