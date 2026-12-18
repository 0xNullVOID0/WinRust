//! Optional desktop companion. Listen for standard Open windows in this desktop
//! only. The original stays alive and validates the path after explicit selection.
#![windows_subsystem="windows"]
#![allow(unsafe_op_in_unsafe_fn)]
use std::{path::PathBuf, ptr::{null,null_mut}};
use windows_sys::{core::w,Win32::{
    Foundation::*, Security::*, System::Threading::*,
    UI::{Accessibility::*, Input::KeyboardAndMouse::IsWindowEnabled, WindowsAndMessaging::*},
}};
use winrust_picker::Choice;

const CHECK: u32 = WM_APP+3;

unsafe fn class(h: HWND, expected:&str) -> bool {
    let mut buf=[0;64];
    let n=GetClassNameW(h,buf.as_mut_ptr(),64);
    buf[..n as usize].iter().copied().eq(expected.encode_utf16())
}

// Only request the four standard Open controls. A hung app must never block the listener.
unsafe fn message(h:HWND,msg:u32,wp:usize,lp:isize) -> Option<usize> {
    let mut value=0;
    (SendMessageTimeoutW(h,msg,wp,lp,SMTO_ABORTIFHUNG|SMTO_BLOCK|SMTO_ERRORONEXIT,80,&mut value)!=0).then_some(value)
}

unsafe fn label(h:HWND) -> Option<String> {
    let mut buf=[0u16;1024];
    let cached=GetWindowTextW(h,buf.as_mut_ptr(),buf.len() as _) as usize;
    let n=if cached>0 { cached } else { message(h,WM_GETTEXT,buf.len(),buf.as_mut_ptr() as _)? };
    if n>=buf.len()-1 { return None; }
    String::from_utf16(&buf[..n]).ok()
}

fn open_button(label:&str) -> bool {
    matches!(label.replace('&',"").trim(),"Open"|"Открыть"|"Öffnen"|"Ouvrir"|"Abrir"|"Aç"|"Otevřít"|"開く"|"開く(O)"|"打开"|"打开(O)"|"開啟"|"開啟(O)"|"열기"|"열기(O)")
}

fn directory(address:&str) -> Option<PathBuf> {
    let p=address.split_once(": ").map_or(address,|(_,s)|s).trim();
    let path=PathBuf::from(p);
    (path.is_absolute() && p.as_bytes().get(1)==Some(&b':')).then_some(path)
}

fn filter(label:&str) -> Option<String> {
    let spec=label.rsplit_once('(').and_then(|(_,s)|s.strip_suffix(')')).unwrap_or(label);
    let spec=if label.eq_ignore_ascii_case("All files") { "*.*" } else { spec };
    if label.contains(['|','\0']) || !spec.split(';').all(|m| m.trim()=="*" || m.trim().starts_with("*.")) { return None; }
    Some(format!("{label}|{spec}|"))
}

unsafe fn desktop_app(pid:u32) -> bool {
    let p=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,pid);
    if p.is_null(){return false;}
    let mut token=null_mut();
    let ok=OpenProcessToken(p,TOKEN_QUERY,&mut token);
    CloseHandle(p);
    if ok==0 { return false; }
    let allowed=[TokenElevation,TokenIsAppContainer].iter().all(|&kind|{
        let (mut value,mut size)=(0u32,0);
        GetTokenInformation(token,kind,&mut value as *mut _ as _,4,&mut size)!=0 && value==0
    });
    CloseHandle(token);
    allowed
}

#[derive(PartialEq)]
struct Dialog {
    pid:u32, thread:u32, name:HWND, ok:HWND, path:PathBuf, spec:String,
}

unsafe fn identify(h:HWND) -> Option<Dialog> {
    if !class(h,"#32770") || IsWindowVisible(h)==0 || IsWindowEnabled(h)==0 { return None; }
    let owner=GetWindow(h,GW_OWNER);
    if !owner.is_null() && !GetPropW(owner,w!("WinRust.DirectPicker")).is_null() { return None; }
    let ok=GetDlgItem(h,IDOK);
    let combo=GetDlgItem(h,0x47c);
    let types=GetDlgItem(h,0x470);
    if !class(ok,"Button") || !class(combo,"ComboBoxEx32") || !class(types,"ComboBox")
        || !class(GetDlgItem(h,IDCANCEL),"Button") { return None; }
    let mut pid=0;
    let thread=GetWindowThreadProcessId(h,&mut pid);
    if pid==GetCurrentProcessId() || !desktop_app(pid) || !open_button(&label(ok)?) { return None; }
    let child=|parent,c| FindWindowExW(parent,null_mut(),c,null());
    let inner=child(combo,w!("ComboBox"));
    if inner.is_null(){return None;}
    let name=child(inner,w!("Edit"));
    if name.is_null() || IsWindowEnabled(name)==0 || IsWindowVisible(name)==0 || message(name,WM_GETTEXTLENGTH,0,0)?!=0 { return None; }
    let mut crumb=h;
    for c in [w!("WorkerW"),w!("ReBarWindow32"),w!("Address Band Root"),w!("msctls_progress32"),w!("Breadcrumb Parent"),w!("ToolbarWindow32")] {
        crumb=child(crumb,c);
        if crumb.is_null(){return None;}
    }
    let path=directory(&label(crumb)?)?;
    let spec=filter(&label(types)?)?;
    Some(Dialog{pid,thread,name,ok,path,spec})
}

unsafe fn present(h:HWND) {
    let Some(dialog)=identify(h) else { return };
    let result=winrust_picker::open(h,Some(&dialog.path),&dialog.spec,true);
    // A changed folder, a new filename, a different dialog reusing an HWND, or
    // a user choosing the original UI all leave the application in charge.
    if result==Choice::Windows || identify(h).as_ref()!=Some(&dialog) { return; }
    match result {
        Choice::File(path)=>{
            let value:Vec<_>=path.as_os_str().encode_wide().chain(Some(0)).collect();
            if message(dialog.name,WM_SETTEXT,0,value.as_ptr() as _)==Some(1)
                && label(dialog.name).as_deref()==path.to_str()
                && GetDlgItem(h,IDOK)==dialog.ok && GetWindowThreadProcessId(dialog.ok,null_mut())==dialog.thread {
                PostMessageW(dialog.ok,BM_CLICK,0,0);
            }
        }
        Choice::Cancel=>{ PostMessageW(h,WM_COMMAND,IDCANCEL as _,0); }
        Choice::Windows=>{}
    }
}

use std::os::windows::ffi::OsStrExt;

unsafe extern "system" fn shown(_:HWINEVENTHOOK,_:u32,h:HWND,obj:i32,id:i32,_:u32,_:u32) {
    if obj==OBJID_WINDOW && id==0 && !h.is_null() && class(h,"#32770") {
        PostThreadMessageW(GetCurrentThreadId(),CHECK,h as _,0);
    }
}

fn main() {
    if winrust_common::proc::elevated() { return; }
    unsafe {
        // A second invocation with --stop signals this desktop companion. No
        // changes to application registrations, DLL loading or shell settings.
        let stop=CreateEventW(null(),1,0,w!("Local\\WinRust.OpenPicker.Stop"));
        if stop.is_null() { return; }
        let running=GetLastError()==ERROR_ALREADY_EXISTS;
        if std::env::args_os().nth(1).is_some_and(|arg| arg=="--stop") {
            SetEvent(stop);
        } else if !running {
            let hook=SetWinEventHook(EVENT_OBJECT_SHOW,EVENT_OBJECT_SHOW,null_mut(),Some(shown),0,0,WINEVENT_OUTOFCONTEXT|WINEVENT_SKIPOWNPROCESS);
            if !hook.is_null() {
                let mut m=MSG::default();
                'listen: while MsgWaitForMultipleObjectsEx(1,&stop,INFINITE,QS_ALLINPUT,MWMO_INPUTAVAILABLE)==WAIT_OBJECT_0+1 {
                    while PeekMessageW(&mut m,null_mut(),0,0,PM_REMOVE)!=0 {
                        if m.message==WM_QUIT {break 'listen;}
                        if m.hwnd.is_null() && m.message==CHECK { present(m.wParam as HWND); }
                        else { TranslateMessage(&m);DispatchMessageW(&m); }
                    }
                }
                UnhookWinEvent(hook);
            }
        }
        CloseHandle(stop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exclude_save_folder_and_unknown_filters() {
        assert!(open_button("&Open"));
        for label in ["Save", "Select Folder", "&Save", "OK", "Save and open"] { assert!(!open_button(label)); }
        assert_eq!(directory(r"Address: D:\Work"),Some(PathBuf::from(r"D:\Work")));
        assert_eq!(directory("Address: This PC"),None);
        assert_eq!(filter("Images (*.png;*.jpg)").as_deref(),Some("Images (*.png;*.jpg)|*.png;*.jpg|"));
        assert_eq!(filter("Special files"),None);
    }
}
