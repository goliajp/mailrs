//! A single atomic manifest changes the names seen by clients. Keeping physical
//! directories in place preserves open sessions, body references and UID history.
use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub(crate) const MAPPED_MARKER: &str = "mailrs-folder-catalog-entry";

const FILE: &str = "mailrs-folder-catalog.json";

#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Catalog {
    pub folders: BTreeMap<String, Folder>,
    pub generation: u32,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Folder {
    pub name: String,
    pub state_name: String,
}

impl Catalog {
    pub fn load(home: &Path) -> io::Result<Self> {
        match File::open(home.join(FILE)) {
            Ok(file) => {
                let catalog: Self = serde_json::from_reader(file)?;
                for component in catalog.folders.keys() {
                    if !component.starts_with('.')
                        || component.contains('\0')
                        || Path::new(component).file_name().and_then(|n| n.to_str())
                            != Some(component.as_str())
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "invalid physical Maildir in folder catalog",
                        ));
                    }
                }
                Ok(catalog)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, home: &Path) -> io::Result<()> {
        let tmp = tempfile::NamedTempFile::new_in(home)?;
        serde_json::to_writer(tmp.as_file(), self)?;
        tmp.as_file().sync_all()?;
        tmp.persist(home.join(FILE))?;
        File::open(home)?.sync_all()
    }
}
