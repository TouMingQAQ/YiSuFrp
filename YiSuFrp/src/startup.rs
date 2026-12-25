//! Opt-in launch at desktop sign-in. Never include server settings or tokens.
use std::{env, io};

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
    use windows_sys::{
        Win32::{
            Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
            System::Registry::{
                HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
                RegSetKeyValueW,
            },
        },
        core::{PCWSTR, w},
    };

    const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const NAME: PCWSTR = w!("YiSuFrp");

    fn command() -> io::Result<Vec<u16>> {
        let exe = env::current_exe()?;
        let mut value = vec![b'"' as u16];
        value.extend(exe.as_os_str().encode_wide());
        value.extend([b'"' as u16, 0]);
        Ok(value)
    }

    fn read(key: PCWSTR) -> io::Result<bool> {
        let mut buf = [0u16; 1024];
        let mut size = std::mem::size_of_val(&buf) as u32;
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key,
                NAME,
                RRF_RT_REG_SZ,
                null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        match code {
            ERROR_FILE_NOT_FOUND => Ok(false),
            ERROR_SUCCESS => Ok(buf[..size as usize / 2] == command()?),
            _ => Err(io::Error::from_raw_os_error(code as i32)),
        }
    }

    fn write(key: PCWSTR, enable: bool) -> io::Result<()> {
        let code = if enable {
            let cmd = command()?;
            if cmd.len() > 260 {
                return Err(io::Error::other("程序路径过长"));
            }
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key,
                    NAME,
                    REG_SZ,
                    cmd.as_ptr().cast(),
                    (cmd.len() * 2) as u32,
                )
            }
        } else if read(key)? {
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, NAME) }
        } else {
            return Ok(());
        };
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(code as i32))
        }
    }

    pub fn enabled() -> io::Result<bool> {
        read(RUN)
    }
    pub fn set(enable: bool) -> io::Result<()> {
        write(RUN, enable)
    }

    #[test]
    fn registry_round_trip_outside_startup() {
        use windows_sys::Win32::System::Registry::RegDeleteKeyW;
        let key: Vec<_> = format!("Software\\YiSuFrp-Test-{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let k = key.as_ptr();
        assert!(!read(k).unwrap());
        write(k, true).unwrap();
        assert!(read(k).unwrap());
        write(k, false).unwrap();
        assert!(!read(k).unwrap());
        unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, k) };
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::{
        fs,
        io::Write,
        path::{Path, PathBuf},
    };

    fn path() -> io::Result<PathBuf> {
        let config = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
            .ok_or_else(|| io::Error::other("找不到配置目录"))?;
        Ok(config.join("autostart/YiSuFrp.desktop"))
    }

    fn entry(exe: &Path) -> io::Result<String> {
        let exe = exe
            .to_str()
            .filter(|s| !s.contains(['\n', '\r']))
            .ok_or_else(|| io::Error::other("程序路径无效"))?;
        // Desktop entries parse string escapes before Exec quoting and field codes.
        let mut quoted = String::new();
        for ch in exe.chars() {
            match ch {
                '\\' => quoted.push_str(r"\\\\"),
                '%' => quoted.push_str("%%"),
                '"' | '$' | '\u{60}' => {
                    quoted.push_str(r"\\");
                    quoted.push(ch);
                }
                _ => quoted.push(ch),
            }
        }
        Ok(format!(
            "[Desktop Entry]\nType=Application\nName=YiSuFrp\nExec=\"{quoted}\"\nTerminal=false\n"
        ))
    }

    fn matches(file: &Path) -> io::Result<bool> {
        match fs::read_to_string(file) {
            Ok(s) => Ok(s == entry(&env::current_exe()?)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn write(file: &Path, enable: bool) -> io::Result<()> {
        if enable {
            let dir = file.parent().unwrap();
            fs::create_dir_all(dir)?;
            let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
            tmp.write_all(entry(&env::current_exe()?)?.as_bytes())?;
            tmp.persist(file)?;
        } else if matches(file)? {
            fs::remove_file(file)?;
        }
        Ok(())
    }

    pub fn enabled() -> io::Result<bool> {
        matches(&path()?)
    }
    pub fn set(enable: bool) -> io::Result<()> {
        write(&path()?, enable)
    }

    #[test]
    fn desktop_entry_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("autostart/YiSuFrp.desktop");
        assert!(!matches(&file).unwrap());
        write(&file, true).unwrap();
        assert!(matches(&file).unwrap());
        write(&file, false).unwrap();
        assert!(!file.exists());
        assert!(
            entry(Path::new("/home/test user/100%/app"))
                .unwrap()
                .contains("Exec=\"/home/test user/100%%/app\"")
        );
    }
}

pub use platform::{enabled, set};
