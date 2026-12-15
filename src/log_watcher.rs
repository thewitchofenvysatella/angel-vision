use crate::log_parser::parse_log_line;
use crate::models::ParsedTelemetry;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

pub struct LogWatcher {
    log_dir: PathBuf,
    active_file: Option<PathBuf>,
    offset: u64,
    carry: String,
    cached_dir_mtime: Option<SystemTime>,
    last_dir_scan: Option<Instant>,
}

impl LogWatcher {
    pub fn new(log_dir: PathBuf) -> Self {
        Self {
            log_dir,
            active_file: None,
            offset: 0,
            carry: String::new(),
            cached_dir_mtime: None,
            last_dir_scan: None,
        }
    }

    pub fn set_log_dir(&mut self, dir: PathBuf) {
        if self.log_dir != dir {
            self.log_dir = dir;
            self.active_file = None;
            self.offset = 0;
            self.carry.clear();
            self.cached_dir_mtime = None;
            self.last_dir_scan = None;
        }
    }

    pub fn active_file(&self) -> Option<&Path> {
        self.active_file.as_deref()
    }

    fn find_newest_log_file(&mut self) -> Option<PathBuf> {
        let dir_meta = fs::metadata(&self.log_dir).ok()?;
        let mtime = dir_meta.modified().ok();
        let now = Instant::now();

        if let (Some(cur), Some(prev_mt), Some(mt), Some(last_scan)) = (
            &self.active_file,
            self.cached_dir_mtime,
            mtime,
            self.last_dir_scan,
        ) {
            if prev_mt == mt && now.duration_since(last_scan).as_secs() < 5 && cur.exists() {
                return Some(cur.clone());
            }
        }

        self.cached_dir_mtime = mtime;
        self.last_dir_scan = Some(now);

        let entries = fs::read_dir(&self.log_dir).ok()?;
        let mut newest: Option<(SystemTime, PathBuf)> = None;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str.starts_with("output_log_") && name_str.ends_with(".txt") {
                if let Ok(meta) = entry.metadata() {
                    if let Ok(modified) = meta.modified() {
                        if newest.as_ref().map(|(t, _)| modified > *t).unwrap_or(true) {
                            newest = Some((modified, entry.path()));
                        }
                    }
                }
            }
        }
        newest.map(|(_, p)| p)
    }

    /// Reads newly appended lines incrementally; returns `(events, is_catchup)`.
    pub fn poll(&mut self) -> (Vec<ParsedTelemetry>, bool) {
        let Some(newest) = self.find_newest_log_file() else {
            return (Vec::new(), false);
        };

        let mut is_catchup = false;
        if self.active_file.as_ref() != Some(&newest) {
            self.active_file = Some(newest.clone());
            self.offset = 0;
            self.carry.clear();
            is_catchup = true;
        }

        let Ok(meta) = fs::metadata(&newest) else {
            self.cached_dir_mtime = None;
            return (Vec::new(), is_catchup);
        };
        let file_len = meta.len();
        if file_len < self.offset {
            self.offset = 0;
            self.carry.clear();
        }
        if file_len == self.offset {
            return (Vec::new(), is_catchup);
        }

        let Ok(mut file) = File::open(&newest) else {
            return (Vec::new(), is_catchup);
        };
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return (Vec::new(), is_catchup);
        }

        let to_read = (file_len - self.offset) as usize;
        let mut buf = Vec::with_capacity(to_read.min(512 * 1024));
        if file.read_to_end(&mut buf).is_err() {
            return (Vec::new(), is_catchup);
        }
        self.offset += buf.len() as u64;

        let text = String::from_utf8_lossy(&buf);
        let mut combined = std::mem::take(&mut self.carry);
        combined.push_str(&text);

        let ends_with_nl = combined.ends_with('\n');
        let mut lines: Vec<&str> = combined.lines().collect();
        if !ends_with_nl {
            if let Some(last) = lines.pop() {
                self.carry = last.to_string();
            }
        }

        let mut events = Vec::new();
        for line in lines {
            if let Some(ev) = parse_log_line(line) {
                events.push(ev);
            }
        }
        (events, is_catchup)
    }
}
