use std::fs;

use mayoli_k151::vault::{Vault, Wifi};
use mayoli_setup::Trouble;
use mayoli_setup::robot::File;
use tempfile::TempDir;

use crate::house::House;
use crate::phone::Result;

#[test]
fn an_interrupted_write_keeps_the_previous_file() -> Result {
    let folder = TempDir::new()?;
    let vault = Vault::open(folder.path())?;
    let wifi = Wifi {
        ssid: "Maison".to_owned(),
        password: "secret".to_owned(),
    };
    vault.store(File::Record, b"old")?;
    vault.store_wifi(&wifi)?;
    vault.store(File::Staged("echo"), b"first")?;
    vault.promote("echo")?;

    fs::write(folder.path().join("draft"), b"ne")?;
    vault.store(File::Staged("echo"), b"sec")?;
    let vault = Vault::open(folder.path())?;
    let kept = vault.load()?;
    assert_eq!(kept.record.as_deref(), Some(b"old".as_slice()));
    assert_eq!(kept.wifi, Some(wifi));
    assert_eq!(kept.games.into_values().collect::<Vec<_>>(), [b"first"]);
    assert!(vault.promote("echo").is_err());

    fs::create_dir(folder.path().join("draft"))?;
    assert!(vault.store(File::Record, b"new").is_err());
    assert_eq!(vault.load()?.record.as_deref(), Some(b"old".as_slice()));
    Ok(())
}

#[test]
fn a_robot_that_cannot_read_its_rights_or_its_recalls_never_starts_over() -> Result {
    for name in ["record", "notices"] {
        let mut house = House::new()?;
        house.switch_off();
        let file = house.folder().join(name);
        for damage in [b"{".as_slice(), b""] {
            drop(fs::remove_file(&file));
            fs::write(&file, damage)?;
            assert!(house.wake().is_err());
            assert_eq!(fs::read(&file)?, damage);
        }
        fs::remove_file(&file)?;
        fs::create_dir(&file)?;
        assert_eq!(house.wake().err(), Some(Trouble::Storage));
    }
    Ok(())
}
