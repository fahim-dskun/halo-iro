use super::*;
use std::fs::{File, OpenOptions};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::{marker::PhantomData, ptr, rc::Rc};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SERVICE_DOES_NOT_EXIST};
use windows_sys::Win32::Security::{
    InitializeSecurityDescriptor, SetSecurityDescriptorDacl, SECURITY_ATTRIBUTES,
    SECURITY_DESCRIPTOR,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_HANDLE,
    SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS, SERVICE_STOPPED,
};
use windows_sys::Win32::{
    Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
        IO::DeviceIoControl,
    },
};

struct ServiceHandle(SC_HANDLE);
impl Drop for ServiceHandle {
    fn drop(&mut self) {
        unsafe { CloseServiceHandle(self.0) };
    }
}

/// A restricted token may read the service registration even when SCM queries are denied.
pub(super) fn service_state() -> Result<DriverState, PawnIoError> {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE,
    };
    match running_service() {
        Ok(()) => Ok(DriverState::Running),
        Err(PawnIoError::AccessDenied) => {
            let mut key = ptr::null_mut();
            let code = unsafe {
                RegOpenKeyExW(
                    HKEY_LOCAL_MACHINE,
                    windows_sys::core::w!(r"SYSTEM\CurrentControlSet\Services\PawnIO"),
                    0,
                    KEY_QUERY_VALUE,
                    &mut key,
                )
            };
            if code == 0 {
                unsafe { RegCloseKey(key) };
                Ok(DriverState::Registered)
            } else if code == windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND {
                Err(PawnIoError::NotInstalled)
            } else {
                Err(access_error(std::io::Error::from_raw_os_error(code as i32)))
            }
        }
        Err(e) => Err(e),
    }
}

/// Returns the directory of the PawnIO service ImagePath, when readable.
pub(super) fn service_module_dir() -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE,
        RRF_RT_REG_SZ,
    };
    let mut key = ptr::null_mut();
    let code = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            windows_sys::core::w!(r"SYSTEM\CurrentControlSet\Services\PawnIO"),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        )
    };
    if code != 0 {
        return None;
    }
    let mut buffer = [0u16; 520];
    let mut len = u32::try_from(buffer.len() * 2).unwrap_or(0);
    let result = unsafe {
        RegGetValueW(
            key,
            ptr::null(),
            windows_sys::core::w!("ImagePath"),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut len,
        )
    };
    unsafe { RegCloseKey(key) };
    if result != 0 || len < 2 {
        return None;
    }
    let image = String::from_utf16_lossy(&buffer[..(len as usize / 2 - 1)])
        .trim_matches('"')
        .to_string();
    std::path::Path::new(&image)
        .parent()
        .map(std::path::Path::to_path_buf)
}

/// Time since Windows started.
pub(super) fn uptime() -> std::time::Duration {
    // SAFETY: no arguments; reads a monotonic counter.
    std::time::Duration::from_millis(unsafe {
        windows_sys::Win32::System::SystemInformation::GetTickCount64()
    })
}

fn running_service() -> Result<(), PawnIoError> {
    // Query-only SCM access works independently of the INF's driver image path.
    let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
    if scm.is_null() {
        return Err(access_error(std::io::Error::last_os_error()));
    }
    let scm = ServiceHandle(scm);
    let service =
        unsafe { OpenServiceW(scm.0, windows_sys::core::w!("PawnIO"), SERVICE_QUERY_STATUS) };
    if service.is_null() {
        let e = std::io::Error::last_os_error();
        return Err(
            if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) {
                PawnIoError::NotInstalled
            } else {
                access_error(e)
            },
        );
    }
    let service = ServiceHandle(service);
    let mut status = SERVICE_STATUS::default();
    if unsafe { QueryServiceStatus(service.0, &mut status) } == 0 {
        return Err(access_error(std::io::Error::last_os_error()));
    }
    match status.dwCurrentState {
        SERVICE_RUNNING => Ok(()),
        SERVICE_STOPPED => Err(PawnIoError::ServiceStopped),
        other => Err(PawnIoError::ServiceUnavailable(other)),
    }
}

fn access_error(e: std::io::Error) -> PawnIoError {
    if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
        PawnIoError::AccessDenied
    } else {
        io(e)
    }
}

pub(super) fn open_device() -> Result<File, PawnIoError> {
    match OpenOptions::new()
        .read(true)
        .write(true)
        .open(r"\\.\PawnIO")
    {
        Ok(file) => Ok(file),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            open_native_device().map_err(access_error)
        }
        Err(e) => Err(access_error(e)),
    }
}

fn open_native_device() -> std::io::Result<File> {
    use windows_sys::Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{NtCreateFile, FILE_OPEN, FILE_SYNCHRONOUS_IO_NONALERT},
    };
    use windows_sys::Win32::{
        Foundation::{
            RtlNtStatusToDosError, GENERIC_READ, GENERIC_WRITE, OBJ_CASE_INSENSITIVE,
            UNICODE_STRING,
        },
        Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, SYNCHRONIZE},
        System::IO::IO_STATUS_BLOCK,
    };
    let mut name: Vec<u16> = r"\Device\PawnIO".encode_utf16().collect();
    let len = (name.len() * 2) as u16;
    let path = UNICODE_STRING {
        Length: len,
        MaximumLength: len,
        Buffer: name.as_mut_ptr(),
    };
    let attrs = OBJECT_ATTRIBUTES {
        Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
        ObjectName: &path,
        Attributes: OBJ_CASE_INSENSITIVE,
        ..Default::default()
    };
    let mut file = ptr::null_mut();
    // All buffers live through this synchronous FILE_OPEN. Successful handles are owned by File.
    let status = unsafe {
        NtCreateFile(
            &mut file,
            GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE,
            &attrs,
            &mut IO_STATUS_BLOCK::default(),
            ptr::null(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            FILE_OPEN,
            FILE_SYNCHRONOUS_IO_NONALERT,
            ptr::null(),
            0,
        )
    };
    if status < 0 {
        return Err(std::io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(status) } as i32,
        ));
    }
    Ok(unsafe { File::from_raw_handle(file) })
}

fn io(e: impl std::fmt::Display) -> PawnIoError {
    PawnIoError::SmbusIo(e.to_string())
}

/// Windows mutex ownership is thread-affine. The marker prevents moving a live guard.
pub struct BusGuard {
    handle: OwnedHandle,
    thread: PhantomData<Rc<()>>,
}
impl BusGuard {
    pub fn acquire() -> Result<Self, PawnIoError> {
        let name: Vec<u16> = GLOBAL_SMBUS_MUTEX.encode_utf16().chain(Some(0)).collect();
        let raw = unsafe { CreateMutexW(ptr::null(), 0, name.as_ptr()) };
        if raw.is_null() {
            return Err(io(std::io::Error::last_os_error()));
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        match unsafe { WaitForSingleObject(raw, 500) } {
            WAIT_OBJECT_0 => Ok(Self {
                handle,
                thread: PhantomData,
            }),
            WAIT_ABANDONED => {
                unsafe { ReleaseMutex(raw) };
                Err(io("SMBus mutex abandoned during a transaction"))
            }
            WAIT_TIMEOUT => Err(PawnIoError::MutexTimeout(GLOBAL_SMBUS_MUTEX)),
            _ => Err(io(std::io::Error::last_os_error())),
        }
    }

    /// Take a named lock that other vendors' apps also use. Any process may open it, so an
    /// elevated halo-iro does not lock normal apps out. An abandoned lock is taken over.
    pub fn acquire_shared(name: &'static str, timeout_ms: u32) -> Result<Self, PawnIoError> {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: both structures outlive the CreateMutexW call that reads them.
        let raw = unsafe {
            let mut sd: SECURITY_DESCRIPTOR = std::mem::zeroed();
            let sd_ptr = ptr::from_mut(&mut sd).cast();
            if InitializeSecurityDescriptor(sd_ptr, 1) == 0
                || SetSecurityDescriptorDacl(sd_ptr, 1, ptr::null(), 0) == 0
            {
                return Err(io(std::io::Error::last_os_error()));
            }
            let sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd_ptr,
                bInheritHandle: 0,
            };
            CreateMutexW(&sa, 0, wide.as_ptr())
        };
        if raw.is_null() {
            return Err(io(std::io::Error::last_os_error()));
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        match unsafe { WaitForSingleObject(raw, timeout_ms) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self {
                handle,
                thread: PhantomData,
            }),
            WAIT_TIMEOUT => Err(PawnIoError::MutexTimeout(name)),
            _ => Err(io(std::io::Error::last_os_error())),
        }
    }
}
impl Drop for BusGuard {
    fn drop(&mut self) {
        unsafe { ReleaseMutex(self.handle.as_raw_handle()) };
    }
}

pub struct Controller {
    file: File,
    pub label: String,
}
impl Controller {
    pub fn open(opt_in: bool) -> Result<Self, PawnIoError> {
        let all = Self::open_all(opt_in)?;
        all.into_iter()
            .next()
            .ok_or_else(|| io("No SMBus adapter detected"))
    }

    pub fn open_all(opt_in: bool) -> Result<Vec<Self>, PawnIoError> {
        if !opt_in {
            return Err(PawnIoError::OptedOut);
        }
        service_state()?;
        let mut controllers = Vec::new();
        let mut errors = Vec::new();

        let load_mod = |module: &str,
                        expected_vendor: Option<u16>,
                        label: &str|
         -> Result<Self, PawnIoError> {
            let file = open_device()?;
            let path = locate_module(module).ok_or_else(|| {
                io(format!(
                    "{module} not found; download the official signed SMBus modules into {}",
                    modules_dir().display()
                ))
            })?;
            let blob = std::fs::read(&path).map_err(|e| io(format!("{}: {e}", path.display())))?;
            let controller = Self {
                file,
                label: label.to_string(),
            };
            let _guard = BusGuard::acquire()?;
            controller.ioctl(0x821, &blob, &mut [])?;
            let mut identity = [0u64; 3];
            controller.call("ioctl_identity", &[], &mut identity)?;
            let vendor = identity[2] as u16;
            if identity[1] == 0 || expected_vendor.is_some_and(|exp| vendor != exp) {
                return Err(io("Unexpected SMBus PCI identity"));
            }
            Ok(controller)
        };

        // AMD PIIX4 exposes primary (port 0) and secondary (port 1) SMBus buses.
        match load_mod(MODULE_AMD_PIIX4, Some(0x1022), "AMD PIIX4 Port 0") {
            Ok(bus0) => {
                controllers.push(bus0);
                if let Ok(bus1) = load_mod(MODULE_AMD_PIIX4, Some(0x1022), "AMD PIIX4 Port 1") {
                    let ok = BusGuard::acquire()
                        .and_then(|_| bus1.call("ioctl_piix4_port_sel", &[1], &mut []))
                        .is_ok();
                    if ok {
                        controllers.push(bus1);
                    }
                }
            }
            Err(e) => errors.push(format!("{MODULE_AMD_PIIX4}: {e}")),
        }

        if controllers.is_empty() {
            match load_mod(MODULE_INTEL_I801, Some(0x8086), "Intel I801") {
                Ok(bus) => controllers.push(bus),
                Err(e) => errors.push(format!("{MODULE_INTEL_I801}: {e}")),
            }
        }

        if let Ok(bus) = load_mod(MODULE_NUVOTON_NCT6793, None, "Nuvoton NCT6793") {
            controllers.push(bus);
        }
        for idx in 0u64..=1 {
            if let Ok(bus) = load_mod(
                MODULE_INTEL_SKYLAKE_IMC,
                None,
                &format!("Intel Skylake IMC {idx}"),
            ) {
                let ok = BusGuard::acquire()
                    .and_then(|_| bus.call("ioctl_smbus_index", &[idx], &mut []))
                    .is_ok();
                if ok {
                    controllers.push(bus);
                }
            }
        }

        if controllers.is_empty() {
            Err(io(errors.join(", ")))
        } else {
            Ok(controllers)
        }
    }
    fn ioctl(&self, n: u32, input: &[u8], out: &mut [u64]) -> Result<(), PawnIoError> {
        let mut written = 0;
        let output_len = std::mem::size_of_val(out) as u32;
        let ok = unsafe {
            DeviceIoControl(
                self.file.as_raw_handle(),
                (41394 << 16) | (n << 2),
                input.as_ptr().cast(),
                u32::try_from(input.len()).map_err(io)?,
                out.as_mut_ptr().cast(),
                output_len,
                &mut written,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io(std::io::Error::last_os_error()));
        }
        if written != output_len {
            return Err(io("Incomplete PawnIO response"));
        }
        Ok(())
    }
    fn call(&self, name: &str, args: &[u64], out: &mut [u64]) -> Result<(), PawnIoError> {
        let mut input = vec![0; 32];
        input[..name.len()].copy_from_slice(name.as_bytes());
        for arg in args {
            input.extend(arg.to_le_bytes());
        }
        self.ioctl(0x841, &input, out)
    }
    // Restrict these transactions to lighting addresses. No SPD (50-57), MR11 or PMIC.
    pub fn dimm_read(
        &self,
        _guard: &BusGuard,
        a: u8,
        r: u8,
        word: bool,
    ) -> Result<u16, PawnIoError> {
        if !matches!(
            (a, r, word),
            (0x18..=0x1f | 0x58..=0x5f, 0x40 | 0x42..=0x44 | 0xa0..=0xaf, false)
                | (0x20..=0x23 | 0x39..=0x3c, 0x81 | 0xa0..=0xaf, false)
                | (0x58..=0x67, 1..=4 | 6, true)
                | (0x67, 0xeb | 0xed, true)
        ) {
            return Err(io("Invalid DIMM query"));
        }
        let mut data = [0];
        self.call(
            "ioctl_smbus_xfer",
            &[a.into(), 1, r.into(), if word { 3 } else { 2 }],
            &mut data,
        )?;
        u16::try_from(data[0]).map_err(io)
    }
    pub fn dimm_write(
        &self,
        _guard: &BusGuard,
        a: u8,
        r: u8,
        value: u16,
        word: bool,
    ) -> Result<(), PawnIoError> {
        let allowed = match (a, r, word) {
            (0x18..=0x1f | 0x58..=0x5f, 0x90..=0xaf, true) => true,
            (0x18..=0x1f | 0x58..=0x5f, 0x61 | 0x21 | 0xa4 | 0xa6, false) => value == 0,
            (0x18..=0x1f | 0x58..=0x5f, 0xb0..=0xb2, false) => true,
            (0x58..=0x67, 8, false) => matches!(value, 0x53 | 0x44),
            (0x58..=0x67, 9 | 0x20 | 0x50..=0x73, false) => true,
            (0x67, 0x28, false) => value == 0x0f,
            (0x67, 0xe1, false) => value == 0x01,
            (0x20..=0x23 | 0x39..=0x3c, 0, true) => {
                matches!(value.swap_bytes(),0x1025..=0x102a|0x1030..=0x1035|0x820f|0x82ee..=0x82f0|0x8300..=0x8307|0x8340..=0x8347|0x8380..=0x8387)
            }
            (0x20..=0x23 | 0x39..=0x3c, 1, false) => true,
            (0x27, 0x11..=0xbf | 0xe1 | 0xe3..=0xe5, false) => true,
            _ => false,
        };
        if !allowed || (!word && value > 255) {
            return Err(io("Invalid DIMM lighting command"));
        }
        self.call(
            "ioctl_smbus_xfer",
            &[
                a.into(),
                0,
                r.into(),
                if word { 3 } else { 2 },
                value.into(),
            ],
            &mut [],
        )
    }
    /// Corsair DRAM color buffer block write (`0x31` for the first 32 bytes, `0x32` for the rest).
    pub fn corsair_write_block(
        &self,
        _guard: &BusGuard,
        addr: u8,
        cmd: u8,
        data: &[u8],
    ) -> Result<(), PawnIoError> {
        if !matches!((addr, cmd), (0x18..=0x1f | 0x58..=0x5f, 0x31 | 0x32))
            || data.is_empty()
            || data.len() > 32
        {
            return Err(io("Invalid Corsair DRAM block write"));
        }
        self.call(
            "ioctl_smbus_xfer",
            &block_write_args(addr, cmd, data),
            &mut [],
        )
    }
    /// Read-only SMBus byte probe (`I2C_SMBUS_BYTE`) for HyperX DRAM (`0x27`) or Patriot Viper (`0x77`).
    pub fn dimm_probe_byte(&self, _guard: &BusGuard, addr: u8) -> Result<u8, PawnIoError> {
        if !matches!(addr, 0x27 | 0x77) {
            return Err(io("Invalid DIMM probe address"));
        }
        let mut out = [0];
        self.call("ioctl_smbus_xfer", &[addr.into(), 1, 0, 1], &mut out)?;
        u8::try_from(out[0]).map_err(io)
    }
    /// Read-only check if a DDR4 SPD slot (`0x50..=0x53`) exists and reports SDRAM type `0x0C` (DDR4).
    pub fn is_ddr4_slot_populated(&self, _guard: &BusGuard, spd_addr: u8) -> bool {
        if !(0x50..=0x53).contains(&spd_addr) {
            return false;
        }
        let mut out = [0];
        self.call("ioctl_smbus_xfer", &[spd_addr.into(), 1, 0x02, 2], &mut out)
            .is_ok()
            && out[0] == 0x0c
    }
    /// Patriot Viper SMBus dual-byte register write on `0x77`.
    pub fn viper_write(
        &self,
        _guard: &BusGuard,
        addr: u8,
        reg: u8,
        val0: u8,
        val1: u8,
        val2: u8,
    ) -> Result<(), PawnIoError> {
        if addr != 0x77 {
            return Err(io("Invalid Patriot Viper address"));
        }
        self.call(
            "ioctl_smbus_xfer",
            &[addr.into(), 0, reg.into(), 2, val0.into()],
            &mut [],
        )?;
        self.call(
            "ioctl_smbus_xfer",
            &[addr.into(), 0, val2.into(), 2, val1.into()],
            &mut [],
        )
    }
    /// Read SMBus block from DMI-verified ASRock Polychrome controller (`0x6A`, reg `0x00` or `0x33`).
    pub fn asrock_read_block(
        &self,
        _guard: &BusGuard,
        addr: u8,
        cmd: u8,
    ) -> Result<Vec<u8>, PawnIoError> {
        if addr != 0x6a || !matches!(cmd, 0x00 | 0x33) {
            return Err(io("Invalid ASRock SMBus block read"));
        }
        let mut out = [0u64; 5];
        self.call(
            "ioctl_smbus_xfer",
            &[addr.into(), 1, cmd.into(), 5],
            &mut out,
        )?;
        Ok(block_read_data(&out))
    }
    /// Write SMBus block to DMI-verified ASRock Polychrome controller (`0x6A`, regs `0x30..=0x35`).
    pub fn asrock_write_block(
        &self,
        _guard: &BusGuard,
        addr: u8,
        cmd: u8,
        data: &[u8],
    ) -> Result<(), PawnIoError> {
        if addr != 0x6a || !(0x30..=0x35).contains(&cmd) || data.is_empty() || data.len() > 32 {
            return Err(io("Invalid ASRock SMBus block write"));
        }
        self.call(
            "ioctl_smbus_xfer",
            &block_write_args(addr, cmd, data),
            &mut [],
        )
    }
    /// Write up to 32-byte SMBus block data to Gigabyte RGB Fusion 2 DRAM (`0x67`, cmd `0x20`).
    pub fn dimm_write_fusion2_block(
        &self,
        _guard: &BusGuard,
        addr: u8,
        cmd: u8,
        data: &[u8],
    ) -> Result<(), PawnIoError> {
        if addr != 0x67 || cmd != 0x20 || data.is_empty() || data.len() > 32 {
            return Err(io("Invalid Fusion2 DRAM block transfer"));
        }
        self.call(
            "ioctl_smbus_xfer",
            &block_write_args(addr, cmd, data),
            &mut [],
        )
    }
    /// Read-only RAM catalog probes. No selector writes, address assignment,
    /// PMIC access or SPD hub transactions. Guard is mandatory at the API boundary.
    pub fn read_catalog(&self, _guard: &BusGuard, a: u8, r: u8) -> Result<u8, PawnIoError> {
        if !matches!((a,r),(0x18..=0x1f|0x58..=0x5f,0x43|0x44)|(0x20..=0x23|0x39..=0x3c,0xa0..=0xaf))
        {
            return Err(io("Unrecognized RAM discovery register"));
        }
        let mut data = [0];
        self.call("ioctl_smbus_xfer", &[a.into(), 1, r.into(), 2], &mut data)?;
        u8::try_from(data[0]).map_err(io)
    }
    /// Only the ENE lighting/motherboard address windows and documented register selectors are exposed.
    pub fn read_ene(&self, _guard: &BusGuard, addr: u8, reg: u8) -> Result<u8, PawnIoError> {
        let valid_addr = (0x70..=0x76).contains(&addr) || matches!(addr, 0x40 | 0x4e | 0x4f);
        if !valid_addr || !(reg == 0x81 || (0xa0..=0xaf).contains(&reg)) {
            return Err(io("Invalid ENE read"));
        }
        let mut out = [0];
        self.call(
            "ioctl_smbus_xfer",
            &[addr.into(), 1, reg.into(), 2],
            &mut out,
        )?;
        u8::try_from(out[0]).map_err(io)
    }
    pub fn select_ene(
        &self,
        _guard: &BusGuard,
        addr: u8,
        register: u16,
    ) -> Result<(), PawnIoError> {
        let valid_addr = (0x70..=0x76).contains(&addr) || matches!(addr, 0x40 | 0x4e | 0x4f);
        if !valid_addr
            || !matches!(
                register,
                0x1000..=0x100f
                    | 0x1030..=0x1035
                    | 0x1c02..=0x1c03
                    | 0x8000..=0x800e
                    | 0x8010..=0x801e
                    | 0x8020..=0x8023
                    | 0x80a0
                    | 0x8100..=0x813f
                    | 0x8160..=0x819f
            )
        {
            return Err(io("Invalid ENE register"));
        }
        self.call(
            "ioctl_smbus_xfer",
            &[addr.into(), 0, 0, 3, register.swap_bytes().into()],
            &mut [],
        )
    }
    pub fn write_ene(&self, _guard: &BusGuard, addr: u8, value: u8) -> Result<(), PawnIoError> {
        let valid_addr = (0x70..=0x76).contains(&addr) || matches!(addr, 0x40 | 0x4e | 0x4f);
        if !valid_addr {
            return Err(io("Invalid ENE address"));
        }
        self.call(
            "ioctl_smbus_xfer",
            &[addr.into(), 0, 1, 2, value.into()],
            &mut [],
        )
    }
}

/// Arguments for an SMBus block write. The modules require all nine cells, and the
/// length byte is packed directly against the data.
fn block_write_args(addr: u8, cmd: u8, data: &[u8]) -> [u64; 9] {
    let mut bytes = [0u8; 40];
    bytes[0] = data.len() as u8;
    bytes[1..=data.len()].copy_from_slice(data);
    let mut args = [addr.into(), 0, cmd.into(), 5, 0, 0, 0, 0, 0];
    for (arg, word) in args[4..].iter_mut().zip(bytes.chunks(8)) {
        *arg = u64::from_le_bytes(word.try_into().expect("8-byte chunk"));
    }
    args
}

/// Unpacks a block read: one length byte, then the data.
fn block_read_data(out: &[u64; 5]) -> Vec<u8> {
    let bytes: Vec<u8> = out.iter().flat_map(|w| w.to_le_bytes()).collect();
    let len = usize::from(bytes[0]).min(32);
    bytes[1..=len].to_vec()
}

/// Downloads one release asset by URL into memory.
fn download_asset(url: &str, label: &str) -> Result<Vec<u8>, PawnIoError> {
    let mut blob = Vec::new();
    let mut reader = ureq::get(url)
        .set("User-Agent", "halo-iro")
        .call()
        .map_err(|e| io(format!("{label}: download failed: {e}")))?
        .into_reader();
    reader
        .read_to_end(&mut blob)
        .map_err(|e| io(format!("{label}: read failed: {e}")))?;
    Ok(blob)
}

/// Fetches the official signed SMBus modules from the PawnIO.Modules GitHub
/// release into `%APPDATA%\halo-iro\pawnio-modules`. Never bundled: the
/// binaries are downloaded only when the user explicitly asks for them.
/// The release attaches the `.bin` modules directly; a `.zip` archive is
/// only used as a fallback when no direct assets are listed.
pub(super) fn fetch_signed_modules() -> Result<(), PawnIoError> {
    let repo = "namazso/PawnIO.Modules";
    let api = format!("https://api.github.com/repos/{repo}/releases/latest");
    let json = ureq::get(&api)
        .set("User-Agent", "halo-iro")
        .call()
        .map_err(|e| io(format!("PawnIO.Modules release lookup failed: {e}")))?
        .into_string()
        .map_err(|e| io(format!("PawnIO.Modules release parse failed: {e}")))?;
    let dir = modules_dir();
    std::fs::create_dir_all(&dir).map_err(|e| io(format!("{}: {e}", dir.display())))?;

    // Preferred path: the release lists the signed modules as individual
    // .bin assets, so download each one straight into the module directory.
    let direct = bin_module_assets(&json);
    if !direct.is_empty() {
        let mut saved = Vec::new();
        for (name, url) in direct {
            let blob = download_asset(&url, name)?;
            if blob.is_empty() {
                return Err(io(format!("{name}: downloaded asset was empty")));
            }
            let target = dir.join(name);
            std::fs::write(&target, &blob).map_err(|e| io(format!("{}: {e}", target.display())))?;
            saved.push(name);
        }
        println!("Saved {} into {}", saved.join(", "), dir.display());
        return Ok(());
    }

    // Fallback: older releases shipped the modules inside a ZIP archive.
    let url = zip_asset_url(&json)
        .ok_or_else(|| io("No SMBus module assets found for PawnIO.Modules"))?;
    let blob = download_asset(&url, "PawnIO.Modules")?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(blob))
        .map_err(|e| io(format!("PawnIO.Modules archive invalid: {e}")))?;
    let mut saved = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| io(format!("PawnIO.Modules archive entry: {e}")))?;
        let name = std::path::Path::new(entry.name())
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if !name.eq_ignore_ascii_case(MODULE_AMD_PIIX4)
            && !name.eq_ignore_ascii_case(MODULE_INTEL_I801)
        {
            continue;
        }
        let mut blob = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut blob)
            .map_err(|e| io(format!("{name}: {e}")))?;
        if blob.is_empty() {
            return Err(io(format!("{name}: archive entry was empty")));
        }
        let target = dir.join(if name.eq_ignore_ascii_case(MODULE_AMD_PIIX4) {
            MODULE_AMD_PIIX4
        } else {
            MODULE_INTEL_I801
        });
        std::fs::write(&target, &blob).map_err(|e| io(format!("{}: {e}", target.display())))?;
        saved.push(
            target
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
        );
    }
    if saved.is_empty() {
        return Err(io("Release archive contains no SMBus modules"));
    }
    println!("Saved {} into {}", saved.join(", "), dir.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn block_length_is_packed_against_the_data() {
        let data: Vec<u8> = (1..=32).collect();
        let args = block_write_args(0x19, 0x31, &data);
        assert_eq!(args[..4], [0x19, 0, 0x31, 5]);
        assert_eq!(args[4].to_le_bytes(), [32, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(args[8].to_le_bytes(), [32, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(block_read_data(args[4..].try_into().unwrap()), data);
        assert_eq!(block_write_args(0x6a, 0x30, &[0x11])[4], 0x1101);
    }
}
