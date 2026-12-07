//! An open radio image and the edits made to it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use chirp_core::radio::Radio;
use chirp_core::{Error, Memory, ModelInfo, RadioFeatures, Result};

use crate::columns::Column;

/// One undoable step: the memories as they were before and after.
#[derive(Debug, Clone)]
struct Change {
    before: Vec<Memory>,
    after: Vec<Memory>,
}

/// Result of a CSV import.
#[derive(Debug, Clone, Default)]
pub struct ImportReport {
    pub imported: usize,
    /// (location, reason) for rows that could not be stored.
    pub skipped: Vec<(u32, String)>,
}

/// An open radio image.
pub struct Session {
    radio: Box<dyn Radio>,
    path: Option<PathBuf>,
    dirty: bool,
    undo: Vec<Change>,
    redo: Vec<Change>,
}

impl Session {
    /// Opens a `.img` file, detecting the radio model.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let radio = chirp_drivers::open_image(path)?;
        Ok(Session {
            radio,
            path: Some(path.to_path_buf()),
            dirty: false,
            undo: vec![],
            redo: vec![],
        })
    }

    /// Wraps a freshly downloaded radio. It has no file yet and counts as unsaved.
    pub fn from_radio(radio: Box<dyn Radio>) -> Self {
        Session {
            radio,
            path: None,
            dirty: true,
            undo: vec![],
            redo: vec![],
        }
    }

    pub fn model(&self) -> &'static ModelInfo {
        self.radio.info()
    }

    pub fn features(&self) -> RadioFeatures {
        self.radio.features()
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// "radio.img" or "Untitled", with a trailing "*" if there are unsaved changes.
    pub fn title(&self) -> String {
        let name = self
            .path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".into());
        if self.dirty {
            format!("{name}*")
        } else {
            name
        }
    }

    /// Saves to the current path; fails if there is none (use [`Session::save_as`]).
    pub fn save(&mut self) -> Result<()> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| Error::InvalidData("no file name yet; use save as".into()))?;
        self.save_as(path)
    }

    pub fn save_as(&mut self, path: impl AsRef<Path>) -> Result<()> {
        self.radio.save(path.as_ref())?;
        self.path = Some(path.as_ref().to_path_buf());
        self.dirty = false;
        Ok(())
    }

    // ---- reading ----

    pub fn memory(&self, number: u32) -> Result<Memory> {
        self.radio.get_memory(number)
    }

    pub fn memories(&self) -> Result<Vec<Memory>> {
        self.radio.memories()
    }

    /// Columns this radio supports, in display order.
    pub fn columns(&self) -> Vec<Column> {
        Column::for_features(&self.features())
    }

    /// The table as text, one row per location (empty slots included).
    /// Cells that don't apply to a channel's tone mode are blank.
    pub fn rows(&self) -> Result<Vec<(Memory, Vec<String>)>> {
        let cols = self.columns();
        Ok(self
            .memories()?
            .into_iter()
            .map(|m| {
                let cells = cols.iter().map(|c| c.display_relevant(&m)).collect();
                (m, cells)
            })
            .collect())
    }

    pub fn choices(&self, column: Column) -> Option<Vec<String>> {
        column.choices(&self.features())
    }

    // ---- editing (all undoable) ----

    /// Parses `value` into `column` of channel `number` and stores it.
    pub fn edit_cell(&mut self, number: u32, column: Column, value: &str) -> Result<Memory> {
        let mut m = self.memory(number)?;
        column.apply(&mut m, value, &self.features())?;
        self.set_memories(vec![m.clone()])?;
        self.memory(number)
    }

    pub fn set_memory(&mut self, mem: Memory) -> Result<()> {
        self.set_memories(vec![mem])
    }

    /// Stores several memories as one undo step. Nothing is changed if any
    /// of them is invalid.
    pub fn set_memories(&mut self, mems: Vec<Memory>) -> Result<()> {
        let features = self.features();
        for m in &mems {
            let problems = features.validate_memory(m);
            if !problems.is_empty() {
                return Err(Error::Validation {
                    number: m.number,
                    problems,
                });
            }
        }
        let before = mems
            .iter()
            .map(|m| self.memory(m.number))
            .collect::<Result<Vec<_>>>()?;
        if let Err(e) = self.write_all(&mems) {
            // Roll back anything partially written.
            let _ = self.write_all(&before);
            return Err(e);
        }
        let after = mems
            .iter()
            .map(|m| self.memory(m.number))
            .collect::<Result<Vec<_>>>()?;
        if before != after {
            self.undo.push(Change { before, after });
            self.redo.clear();
            self.dirty = true;
        }
        Ok(())
    }

    pub fn erase(&mut self, numbers: &[u32]) -> Result<()> {
        self.set_memories(numbers.iter().map(|&n| Memory::empty(n)).collect())
    }

    /// Copies `from` to `to` (overwriting it).
    pub fn copy(&mut self, from: u32, to: u32) -> Result<()> {
        let mut m = self.memory(from)?;
        m.number = to;
        self.set_memory(m)
    }

    /// Swaps two channels in one undo step.
    pub fn swap(&mut self, a: u32, b: u32) -> Result<()> {
        let mut ma = self.memory(a)?;
        let mut mb = self.memory(b)?;
        ma.number = b;
        mb.number = a;
        self.set_memories(vec![ma, mb])
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> Result<bool> {
        let Some(c) = self.undo.pop() else {
            return Ok(false);
        };
        self.write_all(&c.before)?;
        self.redo.push(c);
        self.dirty = true;
        Ok(true)
    }

    pub fn redo(&mut self) -> Result<bool> {
        let Some(c) = self.redo.pop() else {
            return Ok(false);
        };
        self.write_all(&c.after)?;
        self.undo.push(c);
        self.dirty = true;
        Ok(true)
    }

    fn write_all(&mut self, mems: &[Memory]) -> Result<()> {
        mems.iter().try_for_each(|m| self.radio.set_memory(m))
    }

    // ---- CSV ----

    /// Exports non-empty channels as CHIRP CSV.
    pub fn export_csv(&self, path: impl AsRef<Path>) -> Result<usize> {
        let mems: Vec<Memory> = self.memories()?.into_iter().filter(|m| !m.empty).collect();
        chirp_core::csv::write_csv(std::fs::File::create(path)?, &mems)?;
        Ok(mems.len())
    }

    /// Imports a CHIRP CSV as one undo step. Valid rows are stored, invalid
    /// ones reported. With `replace`, locations not in the file are erased.
    pub fn import_csv(&mut self, path: impl AsRef<Path>, replace: bool) -> Result<ImportReport> {
        let features = self.features();
        let rows =
            chirp_core::csv::read_csv(std::fs::File::open(path)?, &features.valid_power_levels)?;
        let mut report = ImportReport::default();
        let mut batch = Vec::new();
        let mut seen = BTreeSet::new();
        for m in rows {
            let problems = features.validate_memory(&m);
            if problems.is_empty() {
                seen.insert(m.number);
                batch.push(m);
            } else {
                report.skipped.push((m.number, problems.join("; ")));
            }
        }
        report.imported = batch.len();
        if replace {
            let (lo, hi) = features.memory_bounds;
            batch.extend((lo..=hi).filter(|n| !seen.contains(n)).map(Memory::empty));
        }
        self.set_memories(batch)?;
        Ok(report)
    }

    /// The underlying radio, for jobs and advanced use.
    pub fn radio(&self) -> &dyn Radio {
        self.radio.as_ref()
    }
}
