//! Last successful token login, protected for the current Windows user.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};
use yisufrp::dpapi::dpapi;

#[derive(Serialize, Deserialize)]
pub struct Login {
    pub server: String,
    pub token: String,
    pub auto_login: bool,
}

pub struct Store {
    path: Option<PathBuf>,
}

impl Store {
    pub fn current_user() -> Self {
        Self {
            path: std::env::var_os("LOCALAPPDATA")
                .filter(|v| !v.is_empty())
                .map(|root| PathBuf::from(root).join("YiSuFrp").join("login.dat")),
        }
    }

    fn path(&self) -> io::Result<&std::path::Path> {
        self.path
            .as_deref()
            .ok_or_else(|| io::Error::other("LOCALAPPDATA unavailable"))
    }

    pub fn load(&self) -> io::Result<Option<Login>> {
        let bytes = match fs::read(self.path()?) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            result => result?,
        };
        let data = dpapi(&bytes, false)?;
        Ok(Some(serde_json::from_slice(&data)?))
    }

    pub fn save(&self, login: &Login) -> io::Result<()> {
        let path = self.path()?;
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let encrypted = dpapi(&serde_json::to_vec(login)?, true)?;
        fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(&encrypted)?;
        file.persist(path)?;
        Ok(())
    }

    // Changing the startup option must never save unverified edits in the form.
    pub fn set_auto_login(&self, enabled: bool) -> io::Result<()> {
        let mut login = self.load()?.ok_or(io::ErrorKind::NotFound)?;
        login.auto_login = enabled;
        self.save(&login)
    }

    pub fn forget(&self) -> io::Result<()> {
        match fs::remove_file(self.path()?) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_login_round_trip_and_forget() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/login.dat");
        let store = Store {
            path: Some(path.clone()),
        };
        assert!(store.load().unwrap().is_none());
        let record = Login {
            server: "127.0.0.1:37123".into(),
            token: "test-only-token-not-for-login".into(),
            auto_login: true,
        };
        store.save(&record).unwrap();
        let bytes = fs::read(&path).unwrap();
        for field in [&record.server, &record.token] {
            assert!(!bytes.windows(field.len()).any(|b| b == field.as_bytes()));
        }
        assert!(store.load().unwrap().unwrap().auto_login);
        store.set_auto_login(false).unwrap();
        let restored = store.load().unwrap().unwrap();
        assert!(restored.server == record.server && restored.token == record.token);
        assert!(!restored.auto_login);
        store.forget().unwrap();
        store.forget().unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn unreadable_record_is_not_replaced_by_changing_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("login.dat");
        let store = Store {
            path: Some(path.clone()),
        };
        fs::write(&path, b"unreadable").unwrap();
        assert!(store.load().is_err());
        assert!(store.set_auto_login(false).is_err());
        assert_eq!(fs::read(path).unwrap(), b"unreadable");
    }

    #[test]
    fn startup_retries_until_manual_logout_and_respects_auto_login() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = eframe::egui::Context::default();
        let new_app = || {
            let mut app = crate::App::new(&ctx);
            app.saved.store.path = Some(dir.path().join("login.dat"));
            app
        };
        let mut app = new_app();
        app.restore_login();
        assert!(!app.busy() && !app.saved.has_record);
        assert!(app.saved.remember && app.saved.auto_login);
        app.server = "127.0.0.1:37123".into();
        // A malformed test token is rejected locally before any network request.
        app.token = "invalid-token".into();
        app.save_login();
        let mut restarted = new_app();
        restarted.restore_login();
        assert!(restarted.automatic && restarted.pending.is_some());
        for _ in 0..100 {
            restarted.poll(&ctx);
            if restarted.retry.active() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        restarted.poll(&ctx);
        assert!(restarted.error && restarted.busy() && restarted.retry.active());
        assert_eq!(restarted.token, app.token);
        restarted.disconnect();
        assert!(!restarted.busy() && !restarted.automatic);
        restarted.saved.store.set_auto_login(false).unwrap();
        let mut manual = new_app();
        manual.restore_login();
        assert!(!manual.busy() && !manual.saved.auto_login);
        assert!(manual.server == app.server && manual.token == app.token);
        manual.saved.store.forget().unwrap();
        manual.saved.remember = false;
        manual.save_login();
        assert!(manual.saved.store.load().unwrap().is_none());
    }
}
