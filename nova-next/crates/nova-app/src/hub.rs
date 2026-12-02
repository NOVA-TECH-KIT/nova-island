//! Native community productivity features. No arbitrary shell commands.
use std::{cell::RefCell, fs, io, path::{Path,PathBuf}, rc::Rc, time::{SystemTime,UNIX_EPOCH}};
use serde_json::{json,Value};
use nova_core::settings::Store;
use windows::Win32::Foundation::HWND;
use crate::App;
const RULES:&str="nova-productivity-hub.json";
const JOURNAL:&str="hub-mode-baseline.json";
const KEYS:&[&str]=&["reminders","news","dlToasts","noBlur","noAnimations"];
const MODES:&[&str]=&["normal","work","focus","gaming"];
fn now()->u64{SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64}
fn err(s:&str)->Value{json!({"ok":false,"error":s})}
fn safe(p:&Path)->bool{p.is_absolute()&&fs::metadata(p).is_ok_and(|m|m.is_file())&&p.canonicalize().is_ok_and(|c|c==p)}
fn selected(s:&str)->Option<PathBuf>{let p=Path::new(s);if !p.is_absolute(){return None}let p=p.canonicalize().ok()?;safe(&p).then_some(p)}
fn rule(v:&Value)->Option<Value>{
 let t=v["trigger"].as_str()?;let m=v["mode"].as_str()?;let val=v["value"].as_str()?.trim();
 if !MODES.contains(&m){return None}
 let ok=match t{"app"=>(2..=50).contains(&val.len())&&val.bytes().all(|b|b.is_ascii_alphanumeric()||b"_. -".contains(&b)),
 "time"=>val.len()==5&&val.as_bytes()[2]==b':'&&val.get(..2).and_then(|s|s.parse::<u8>().ok()).is_some_and(|n|n<24)&&val.get(3..).and_then(|s|s.parse::<u8>().ok()).is_some_and(|n|n<60),_=>false};
 ok.then(||json!({"id":v["id"].as_str().unwrap_or(""),"trigger":t,"mode":m,"value":val,"enabled":v["enabled"]!=false}))
}
fn scan(dir:&Path,depth:u8,out:&mut Vec<PathBuf>,budget:&mut usize){
 if depth>4||out.len()>=1600||*budget==0{return}
 let Ok(entries)=fs::read_dir(dir)else{return};
 for e in entries{if *budget==0||out.len()>=1600{break}*budget-=1;let Ok(e)=e else{continue};
 let p=e.path();let Ok(m)=fs::symlink_metadata(&p)else{continue};use std::os::windows::fs::MetadataExt;
 if m.file_attributes()&0x400!=0{continue}if m.is_dir(){scan(&p,depth+1,out,budget)}else if m.is_file(){if let Ok(p)=p.canonicalize(){out.push(p)}}}
}
struct Hub{mode:String,base:Option<Value>,rules:Vec<Value>,auto:bool,owner:bool,fg:String,minute:String,files:Vec<PathBuf>,index:Vec<PathBuf>,folder:String,activities:Vec<Value>,seq:u64}
impl Hub{
 fn load()->Self{let d=Store::new(crate::data_dir()).load(RULES).unwrap_or(Value::Null);Self{mode:"normal".into(),base:None,rules:d["rules"].as_array().into_iter().flatten().filter_map(rule).take(25).collect(),auto:d["automationOn"]==true,owner:false,fg:String::new(),minute:String::new(),files:vec![],index:vec![],folder:String::new(),activities:vec![],seq:0}}
 fn save(&self){let _=Store::new(crate::data_dir()).save(RULES,&json!({"rules":self.rules,"automationOn":self.auto}));}
 fn log(&mut self,title:&str,status:&str)->u64{self.seq+=1;self.activities.insert(0,json!({"id":self.seq,"title":title,"status":status,"at":now()}));self.activities.truncate(35);self.seq}
 fn done(&mut self,id:u64,r:Result<(),String>){if let Some(a)=self.activities.iter_mut().find(|a|a["id"].as_u64()==Some(id)){match r{Ok(())=>a["status"]=json!("done"),Err(e)=>{a["status"]=json!("failed");a["title"]=json!(e)}}}}
 fn state(&self,app:&Rc<RefCell<App>>)->Value{let d=app.borrow().downloads.snapshot();let rows:Vec<_>=d["items"].as_array().into_iter().flatten().take(10).map(|x|json!({"name":x["name"],"status":x["status"],"percent":x["total"].as_f64().filter(|n|*n>0.0).map(|n|(100.0*x["downloaded"].as_f64().unwrap_or(0.0)/n).round().clamp(0.0,100.0))})).collect();let files:Vec<_>=self.files.iter().map(|p|json!({"name":p.file_name().unwrap_or_default().to_string_lossy(),"kind":"file"})).collect();json!({"mode":self.mode,"automationOn":self.auto,"rules":self.rules,"activities":self.activities,"drop":files,"downloads":rows,"searchFolder":self.folder,"searchCount":self.index.len(),"phone":{"running":false,"available":false}})}
}
thread_local!{static HUB:RefCell<Option<Hub>>=const{RefCell::new(None)};}
fn with<T>(f:impl FnOnce(&mut Hub)->T)->T{HUB.with(|h|f(h.borrow_mut().get_or_insert_with(Hub::load)))}
pub fn recover(f:&mut nova_core::features::Features,dir:&Path){if let Some(v)=Store::new(dir.to_path_buf()).load(JOURNAL){if v.is_object(){f.set(&v);}let _=fs::remove_file(dir.join(JOURNAL));}}
fn mode(app:&Rc<RefCell<App>>,m:&str,owner:bool)->bool{
 if !MODES.contains(&m){return false}let before=app.borrow().core.features.get();
 let patch=with(|h|{if m=="normal"{h.mode=m.into();h.owner=false;return h.base.clone()}
 if h.base.is_none(){let b=Value::Object(KEYS.iter().map(|k|(k.to_string(),before[*k].clone())).collect());if Store::new(crate::data_dir()).save(JOURNAL,&b).is_err(){return None}h.base=Some(b)}
 let mut p=h.base.clone().unwrap_or(Value::Null);if m=="work"{p["news"]=json!(false)}
 if matches!(m,"focus"|"gaming"){for k in ["reminders","news","dlToasts"]{p[k]=json!(false)}}if m=="gaming"{p["noBlur"]=json!(true);p["noAnimations"]=json!(true)}
 h.mode=m.into();h.owner=owner;Some(p)});
 if let Some(p)=patch{let changed=app.borrow_mut().core.features.set(&p);if changed{let f={let a=app.borrow();a.glass.island_features(&a.core.features)};(app.borrow().core.send)("features",f);{let mut a=app.borrow_mut();a.core.update_ghost();a.core.update_visibility();}crate::after_change(app);crate::features_changed(app,&before);}
 if m=="normal"{with(|h|h.base=None);let _=fs::remove_file(crate::data_dir().join(JOURNAL));}}else if m!="normal"{return false}
 with(|h|{h.log(&format!("الوضع: {m}"),"done");});true
}
pub fn restore(a:&Rc<RefCell<App>>){if with(|h|h.base.is_some()){mode(a,"normal",false);}}
pub fn on_media(a:&Rc<RefCell<App>>,v:&Value){let Some(fg)=v["fgProc"].as_str()else{return};let fg=fg.to_ascii_lowercase();let m=with(|h|{if h.fg==fg{return None}h.fg=fg.clone();if !h.auto{return None}h.rules.iter().find(|r|r["enabled"]==true&&r["trigger"]=="app"&&fg.contains(&r["value"].as_str().unwrap_or("").to_ascii_lowercase())).and_then(|r|r["mode"].as_str().map(str::to_owned)).or_else(||h.owner.then(||"normal".into()))});if let Some(m)=m{mode(a,&m,true);}}
pub fn tick(a:&Rc<RefCell<App>>){if !with(|h|h.auto){return}let mut t=windows::Win32::Foundation::SYSTEMTIME::default();unsafe{windows::Win32::System::SystemInformation::GetLocalTime(&mut t);}let time=format!("{:02}:{:02}",t.wHour,t.wMinute);let k=format!("{}-{}-{} {time}",t.wYear,t.wMonth,t.wDay);let m=with(|h|{if h.minute==k{return None}h.minute=k;h.rules.iter().find(|r|r["enabled"]==true&&r["trigger"]=="time"&&r["value"]==time.as_str()).and_then(|r|r["mode"].as_str().map(str::to_owned))});if let Some(m)=m{mode(a,&m,true);}}
fn find(a:&Rc<RefCell<App>>,q:&str)->Value{let q=q.trim().chars().take(120).collect::<String>().to_lowercase();let mut out=vec![];for(id,title,sub)in[("hub:files","Magic Drop","اختيار الملفات"),("hub:folder","بحث الملفات","اختر مجلدًا"),("hub:work","Work Mode","وضع العمل"),("hub:focus","Focus Mode","التركيز"),("hub:gaming","Gaming Mode","الألعاب"),("hub:normal","Normal Mode","العادي"),("hub:settings","Settings","الإعدادات")]{if q.is_empty()||format!("{title} {sub}").to_lowercase().contains(&q){out.push(json!({"id":id,"title":title,"sub":sub,"type":"command"}));}}
 if !q.is_empty(){let apps=a.borrow().apps.hub_catalog();for x in apps.as_array().into_iter().flatten(){if x["name"].as_str().unwrap_or("").to_lowercase().contains(&q){out.push(json!({"id":format!("app:{}",x["id"].as_str().unwrap_or("")),"title":x["name"],"sub":"افتح التطبيق","type":"app"}));}if out.len()>=48{break}}
 with(|h|for p in &h.index{let name=p.file_name().unwrap_or_default().to_string_lossy();if name.to_lowercase().contains(&q){out.push(json!({"id":format!("file:{}",p.to_string_lossy()),"title":name,"sub":"افتح الملف","type":"file"}));}if out.len()>=55{break}});}json!(out)}
fn pick(h:Option<HWND>){if let Some(p)=crate::files::pick(h,"اختر ملفًا",false,None).and_then(|s|selected(&s)){with(|h|{if h.files.len()<60&&!h.files.contains(&p){h.files.push(p);h.log("أضيف ملف","done");}});}}
fn folder(h:Option<HWND>){if let Some(p)=crate::files::pick(h,"اختر مجلد البحث",true,None){if let Ok(d)=Path::new(&p).canonicalize(){let mut f=vec![];let mut budget=20000;scan(&d,0,&mut f,&mut budget);with(|h|{h.folder=p;h.index=f;h.log("تمت فهرسة المجلد","done");});}}}
fn copy(src:&Path,dest:&Path)->io::Result<()>{if !safe(src){return Err(io::Error::new(io::ErrorKind::InvalidInput,"Source changed"))}let target=dest.join(src.file_name().ok_or(io::Error::new(io::ErrorKind::InvalidInput,"Missing name"))?);let mut i=fs::File::open(src)?;let mut o=fs::OpenOptions::new().write(true).create_new(true).open(&target)?;if let Err(e)=io::copy(&mut i,&mut o){drop(o);let _=fs::remove_file(target);return Err(e)}Ok(())}
fn op(a:&Rc<RefCell<App>>,hwnd:Option<HWND>,op:&str)->Value{let files=with(|h|h.files.clone());if files.is_empty(){return err("اختر الملفات أولًا")}
 if op=="paths"{a.borrow().system.write_quiet(&files.iter().map(|p|p.to_string_lossy().into_owned()).collect::<Vec<_>>().join("\n"));return json!({"ok":true})}
 if op=="reveal"{if safe(&files[0]){crate::files::reveal(&files[0].to_string_lossy());return json!({"ok":true})}return err("File unavailable")}
 if !matches!(op,"zip"|"copy"){return err("Unknown action")}if op=="zip"&&!files.iter().all(|p|p.parent()==files[0].parent()){return err("اختر ملفات من مجلد واحد")}
 let Some(dest)=crate::files::pick(hwnd,"اختر مجلد الوجهة",true,None).and_then(|p|PathBuf::from(p).canonicalize().ok())else{return err("أُلغي الاختيار")};
 let op=op.to_owned();let id=with(|h|h.log(if op=="zip"{"إنشاء ZIP"}else{"نسخ الملفات"},"running"));let bus=a.borrow().bus.clone();
 std::thread::spawn(move||{let r=(||->Result<(),String>{if op=="copy"{for p in &files{copy(p,&dest).map_err(|e|e.to_string())?;}return Ok(())}if !files.iter().all(|p|safe(p)){return Err("Source changed".into())}
 let output=dest.join(format!("Music-Island-{}.zip",now()));fs::OpenOptions::new().write(true).create_new(true).open(&output).map_err(|e|e.to_string())?;
 let r=(||->Result<(),String>{let root=std::env::var_os("SystemRoot").ok_or("Missing SystemRoot")?;let mut cmd=std::process::Command::new(PathBuf::from(root).join("System32").join("tar.exe"));use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000).arg("-a").arg("-cf").arg(&output).arg("-C").arg(files[0].parent().ok_or("Missing source")?);for p in &files{cmd.arg(Path::new(".").join(p.file_name().ok_or("Missing name")?));}if cmd.status().map_err(|e|e.to_string())?.success(){Ok(())}else{Err("ZIP failed".into())}})();if r.is_err(){let _=fs::remove_file(&output);}r})();bus.ui(move |_|with(|h|h.done(id,r)));});json!({"ok":true,"pending":true})}
pub fn channel(a:&Rc<RefCell<App>>,c:&str,arg:&Value)->Value{let hwnd=a.borrow().hub_win.as_ref().map(|p|p.hwnd);let v=arg.as_str().unwrap_or("");match c{
 "hub-close"=>{crate::prefs::close_kind(crate::prefs::Kind::Hub);return json!({"ok":true})},
 "hub-find"=>return find(a,v),"hub-search-folder"=>folder(hwnd),"hub-pick"=>pick(hwnd),"hub-drag-files"=>{let f=arg.as_array().into_iter().flatten().filter_map(Value::as_str).filter_map(selected).take(60).collect();with(|h|h.files=f);},
 "hub-mode"=>{if !mode(a,v,false){return err("Mode unavailable")}},
 "hub-automation-toggle"=>{let r=with(|h|{h.auto=arg==true;h.save();!h.auto&&h.owner});if r{mode(a,"normal",false);}},
 "hub-rule-add"=>{let Some(mut r)=rule(arg)else{return err("قاعدة غير صالحة")};if !with(|h|{if h.rules.len()>=25{return false}h.seq+=1;r["id"]=json!(format!("{:x}-{:x}",now(),h.seq));h.rules.push(r);h.save();true}){return err("25 قاعدة كحد أقصى")}},
 "hub-rule-remove"=>with(|h|{h.rules.retain(|r|r["id"]!=v);h.save();}),"hub-drop-action"=>return op(a,hwnd,v),
 "hub-execute"=>{if let Some(n)=v.strip_prefix("calc:"){if n.len()<=32&&n.parse::<f64>().is_ok_and(|n|n.is_finite()&&n.abs()<=1e14){a.borrow().system.write_quiet(n);return json!({"ok":true})}return err("Invalid result")}
 if let Some(id)=v.strip_prefix("app:"){let apps=a.borrow().apps.clone();if !apps.hub_catalog().as_array().is_some_and(|x|x.iter().any(|x|x["id"]==id)){return err("Unknown app")}let id=id.to_owned();std::thread::spawn(move||apps.launch(&id,false));return json!({"ok":true})}
 if let Some(p)=v.strip_prefix("file:"){let p=PathBuf::from(p);if with(|h|h.index.contains(&p))&&safe(&p){crate::files::open(&p.to_string_lossy());return json!({"ok":true})}return err("Unknown file")}
 match v{"hub:files"=>pick(hwnd),"hub:folder"=>folder(hwnd),"hub:settings"=>crate::prefs::open(None),"hub:normal"|"hub:work"|"hub:focus"|"hub:gaming"=>{if !mode(a,&v[4..],false){return err("Mode unavailable")}},_=>return err("Unknown command")}},
 "hub-state"=>(),c if c.starts_with("hub-phone")=>return err("Phone Connect is not available in the native preview"),_=>return err("Unknown command")}with(|h|h.state(a))}
#[cfg(test)]mod tests{use super::*;#[test]fn allowed_rules(){assert!(rule(&json!({"trigger":"time","value":"23:59","mode":"focus"})).is_some());assert!(rule(&json!({"trigger":"time","value":"24:00","mode":"focus"})).is_none());assert!(rule(&json!({"trigger":"app","value":"cmd.exe;anything","mode":"gaming"})).is_none());assert!(rule(&json!({"trigger":"app","value":"Code.exe","mode":"work"})).is_some());}}
