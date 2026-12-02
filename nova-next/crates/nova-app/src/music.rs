//! Community local music library. Only native-dialog selected audio is served.
use std::{cell::RefCell, collections::HashSet, fs, path::{Path, PathBuf}};
use serde_json::{json, Value};
use windows::Win32::Foundation::HWND;
use nova_core::settings::Store;

const STORE: &str = "local-music.json";
const LIMIT: usize = 5000;
const MAX_BYTES: u64 = 32 * 1024 * 1024;
fn audio(path: &Path) -> bool {
    matches!(path.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase().as_str(),
        "mp3"|"wav"|"m4a"|"aac"|"ogg"|"opus"|"flac"|"webm")
        && fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES)
}
fn add_track(path: &Path, out: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>) {
    if out.len() >= LIMIT || !audio(path) { return; }
    if let Ok(p) = path.canonicalize() { if seen.insert(p.clone()) { out.push(p); } }
}
fn scan(folder: &Path, out: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>, depth: usize, budget: &mut usize) {
    if depth > 12 || out.len() >= LIMIT || *budget == 0 { return; }
    let Ok(entries) = fs::read_dir(folder) else { return; };
    let mut entries: Vec<_> = entries.take(*budget).flatten().collect();
    *budget = budget.saturating_sub(entries.len());
    entries.sort_by_key(|e| e.file_name().to_string_lossy().to_lowercase());
    for entry in entries {
        if out.len() >= LIMIT { break; }
        let Ok(kind) = entry.file_type() else { continue; };
        if kind.is_symlink() { continue; }
        let p = entry.path();
        // Windows junctions and reparse points must not escape the chosen directory.
        if let Ok(meta) = fs::symlink_metadata(&p) {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 { continue; }
        }
        if kind.is_dir() { scan(&p, out, seen, depth + 1, budget); }
        else if kind.is_file() { add_track(&p, out, seen); }
    }
}
fn list(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned)).take(LIMIT).collect()
}
struct Library { folders: Vec<String>, files: Vec<String>, tracks: Vec<PathBuf>, urls: Vec<String>, config: Value }
impl Library {
    fn load() -> Self {
        let data = Store::new(crate::data_dir()).load(STORE).unwrap_or(Value::Null);
        let mut lib = Self { folders: list(&data["folders"]), files: list(&data["files"]), tracks: Vec::new(), urls: Vec::new(), config: json!({"volume":70,"shuffle":false,"repeat":"all","pauseAtPrayer":false}) };
        lib.configure(&data);
        lib.refresh();
        lib
    }
    fn configure(&mut self, p: &Value) {
        if let Some(v) = p["volume"].as_f64() { self.config["volume"] = json!(v.round().clamp(0.0,100.0)); }
        for k in ["shuffle","pauseAtPrayer"] { if let Some(v) = p[k].as_bool() { self.config[k] = json!(v); } }
        if let Some(v) = p["repeat"].as_str() { if matches!(v,"all"|"one"|"off") { self.config["repeat"] = json!(v); } }
    }
    fn refresh(&mut self) {
        let mut seen = HashSet::new(); let mut budget = 30_000usize;
        self.tracks.clear();
        for f in &self.folders { if let Ok(p) = Path::new(f).canonicalize() { scan(&p, &mut self.tracks, &mut seen, 0, &mut budget); } }
        for f in &self.files { add_track(Path::new(f), &mut self.tracks, &mut seen); }
        self.urls = nova_web::set_music_tracks(&self.tracks);
    }
    fn save(&self) {
        let mut v = self.config.clone();
        v["folders"] = json!(self.folders); v["files"] = json!(self.files);
        let _ = Store::new(crate::data_dir()).save(STORE,&v);
    }
    fn snapshot(&self) -> Value {
        let tracks: Vec<_> = self.tracks.iter().zip(&self.urls).map(|(p,url)| json!({"path":p.to_string_lossy(),"name":p.file_stem().unwrap_or_default().to_string_lossy(),"url":url})).collect();
        json!({"folders":self.folders,"filesCount":self.files.len(),"tracks":tracks,"settings":self.config,"limit":LIMIT})
    }
}
thread_local! { static LIB: RefCell<Option<Library>> = const { RefCell::new(None) }; }
pub fn channel(c: &str, arg: &Value, hwnd: HWND) -> Value {
    // Show dialogs before borrowing the thread-local library: the dialog pumps window messages.
    let selected = match c {
        "local-music-add-folder" => crate::files::pick(Some(hwnd),"اختيار مجلد الموسيقى",true,None),
        "local-music-add-files" => crate::files::pick(Some(hwnd),"اختيار ملف موسيقى",false,Some(("Audio","*.mp3;*.wav;*.m4a;*.aac;*.ogg;*.opus;*.flac;*.webm"))),
        _ => None,
    };
    LIB.with(|cell| {
        let mut guard = cell.borrow_mut();
        let lib = guard.get_or_insert_with(Library::load);
        match c {
            "local-music-add-folder" | "local-music-add-files" => {
                if let Some(p) = selected {
                    let p = PathBuf::from(p);
                    let folder = c == "local-music-add-folder";
                    if (folder && p.is_dir()) || (!folder && audio(&p)) {
                        let list = if folder { &mut lib.folders } else { &mut lib.files };
                        if list.len() < LIMIT { if let Ok(p) = p.canonicalize() {
                            let p = p.to_string_lossy().into_owned(); if !list.contains(&p) { list.push(p); }
                        } }
                        lib.refresh(); lib.save();
                    }
                }
            }
            "local-music-refresh" => lib.refresh(),
            "local-music-clear" => { lib.folders.clear(); lib.files.clear(); lib.refresh(); lib.save(); }
            "local-music-config" => { lib.configure(arg); lib.save(); }
            "local-music-snapshot" => (),
            _ => return Value::Null,
        }
        lib.snapshot()
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn audio_extensions_and_size() {
        let root = std::env::temp_dir().join(format!("music-island-test-{}",std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let valid = root.join("track.MP3"); let invalid = root.join("not.txt");
        fs::write(&valid,b"sample").unwrap(); fs::write(&invalid,b"sample").unwrap();
        assert!(audio(&valid)); assert!(!audio(&invalid));
        let mut out=Vec::new(); let mut seen=HashSet::new();
        add_track(&valid,&mut out,&mut seen); add_track(&valid,&mut out,&mut seen);
        assert_eq!(out.len(),1); fs::remove_dir_all(&root).unwrap();
    }
}
