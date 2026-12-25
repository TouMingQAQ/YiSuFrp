use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::PathBuf,
};

#[derive(Default, Serialize, Deserialize)]
pub struct Credentials {
    pub server: String,
    pub token: String,
}

impl Credentials {
    pub fn valid_input(&self) -> bool {
        !self.server.is_empty()
            && self.server.len() <= 259
            && self
                .server
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-:".contains(&c))
            && self.token.starts_with("ys2_")
            && self.token.len() == 90
            && self
                .token
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
    }
}

pub struct Store(PathBuf);

impl Store {
    pub fn current() -> io::Result<Self> {
        #[cfg(windows)]
        let base = env::var_os("LOCALAPPDATA").map(PathBuf::from);
        #[cfg(not(windows))]
        let base = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")));
        let base = base
            .filter(|p| p.is_absolute())
            .ok_or_else(|| io::Error::other("找不到用户配置目录"))?;
        Ok(Self(base.join("YiSuFrp")))
    }

    fn file(&self) -> PathBuf {
        self.0
            .join(if cfg!(windows) { "tui.dat" } else { "tui.json" })
    }

    fn prepare(&self) -> io::Result<()> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.recursive(true).create(&self.0)
    }

    pub fn lock(&self) -> io::Result<fs::File> {
        self.prepare()?;
        let file = fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.0.join("tui.lock"))?;
        file.try_lock().map_err(|e| match e {
            fs::TryLockError::WouldBlock => {
                io::Error::other("终端客户端已运行，请先退出或停止后台服务")
            }
            fs::TryLockError::Error(e) => e,
        })?;
        Ok(file)
    }

    pub fn load(&self) -> io::Result<Option<Credentials>> {
        let file = match fs::File::open(self.file()) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if file.metadata()?.permissions().mode() & 0o077 != 0 {
                return Err(io::Error::other("凭据权限过宽，请将 tui.json 权限设为 600"));
            }
        }
        let mut bytes = Vec::new();
        file.take(65537).read_to_end(&mut bytes)?;
        if bytes.len() > 65536 {
            return Err(io::Error::other("终端登录记录过大"));
        }
        #[cfg(windows)]
        let bytes = yisufrp::dpapi::dpapi(&bytes, false)?;
        let login: Credentials = serde_json::from_slice(&bytes)
            .map_err(|_| io::Error::other("无法读取终端登录记录，请重新登录"))?;
        if !login.valid_input() {
            return Err(io::Error::other("终端登录记录无效，请重新登录"));
        }
        Ok(Some(login))
    }

    pub fn save(&self, login: &Credentials) -> io::Result<()> {
        self.prepare()?;
        let bytes = serde_json::to_vec(login)?;
        #[cfg(windows)]
        let bytes = yisufrp::dpapi::dpapi(&bytes, true)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        file.write_all(&bytes)?;
        file.persist(self.file())?;
        Ok(())
    }

    pub fn forget(&self) -> io::Result<()> {
        match fs::remove_file(self.file()) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_storage_and_single_owner() {
        let root = tempfile::tempdir().unwrap();
        let store = Store(root.path().join("test"));
        let guard = store.lock().unwrap();
        assert!(store.lock().is_err());
        drop(guard);
        assert!(store.lock().is_ok());
        let login = Credentials {
            server: "localhost:7000".into(),
            token: format!("ys2_{}", "A".repeat(86)),
        };
        store.save(&login).unwrap();
        assert!(store.load().unwrap().unwrap().token == login.token);
        #[cfg(windows)]
        assert!(
            !fs::read(store.file())
                .unwrap()
                .windows(login.token.len())
                .any(|w| w == login.token.as_bytes())
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(store.file()).unwrap().permissions().mode() & 0o777,
                0o600
            );
            fs::set_permissions(store.file(), fs::Permissions::from_mode(0o644)).unwrap();
            assert!(store.load().is_err());
        }
        store.forget().unwrap();
        assert!(store.load().unwrap().is_none());
    }
}
