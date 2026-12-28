//! macOS login keychain: never write OAuth refresh tokens to config or process arguments.
//! Separate service name per profile. Only explicitly opted-in accounts are persisted.
#[cfg(target_os="macos")]
mod native {
    use std::ffi::{c_char,c_void};
    use std::ptr::{null,null_mut};
    use sha2::{Sha256,Digest};
    type Item = *mut c_void;
    const MISSING: i32 = -25300;
    const DUPLICATE: i32 = -25299;
    const ACCOUNT: &[u8] = b"google-drive-refresh";
    #[link(name="Security",kind="framework")]
    unsafe extern "C" {
        fn SecKeychainFindGenericPassword(keychain:*const c_void, service_len:u32, service:*const c_char, account_len:u32, account:*const c_char, len:*mut u32, data:*mut *mut c_void, item:*mut Item)->i32;
        fn SecKeychainAddGenericPassword(keychain:*const c_void, service_len:u32, service:*const c_char, account_len:u32, account:*const c_char, len:u32, data:*const c_void, item:*mut Item)->i32;
        fn SecKeychainItemModifyAttributesAndData(item:Item, attrs:*const c_void,len:u32,data:*const c_void)->i32;
        fn SecKeychainItemFreeContent(attrs:*mut c_void,data:*mut c_void)->i32;
        fn SecKeychainItemDelete(item:Item)->i32;
    }
    #[link(name="CoreFoundation",kind="framework")]
    unsafe extern "C" { fn CFRelease(obj:*const c_void); }
    fn service()->String {
        let dir=crate::config::config_dir();
        let path=dir.canonicalize().unwrap_or(dir);
        format!("HomeDrop.GoogleDrive.{}",hex::encode(Sha256::digest(path.to_string_lossy().as_bytes())))
    }
    fn check(code:i32)->Result<(),String>{
        if code==0 {Ok(())} else {Err(format!("macOS 鑰匙圈無法完成操作 ({code})"))}
    }
    unsafe fn find(service:&str,len:*mut u32,data:*mut *mut c_void,item:*mut Item)->i32 {
        unsafe{SecKeychainFindGenericPassword(null(),service.len() as u32,service.as_ptr().cast(),ACCOUNT.len() as u32,ACCOUNT.as_ptr().cast(),len,data,item)}
    }
    pub fn load()->Result<Option<String>,String>{
        let service=service();let mut len=0;let mut data=null_mut();
        unsafe{
            let code=find(&service,&mut len,&mut data,null_mut());
            if code==MISSING{return Ok(None)}
            check(code)?;
            if data.is_null(){return Err("鑰匙圈資料無效".into())}
            let result=if len>0 && len<=16384 {
                String::from_utf8(std::slice::from_raw_parts(data.cast::<u8>(),len as usize).to_vec()).map(Some).map_err(|_|"鑰匙圈資料無效".into())
            } else { Err("鑰匙圈資料無效".into()) };
            SecKeychainItemFreeContent(null_mut(),data);
            result
        }
    }
    pub fn save(value:&str)->Result<(),String>{
        if value.is_empty()||value.len()>16384{return Err("Google 授權資料無效".into())}
        let service=service();
        unsafe {
            let code=SecKeychainAddGenericPassword(null(),service.len() as u32,service.as_ptr().cast(),ACCOUNT.len() as u32,ACCOUNT.as_ptr().cast(),value.len() as u32,value.as_ptr().cast(),null_mut());
            if code!=DUPLICATE{return check(code);}
            let mut item=null_mut();
            check(find(&service,null_mut(),null_mut(),&mut item))?;
            if item.is_null(){return Err("找不到鑰匙圈項目".into());}
            let result=check(SecKeychainItemModifyAttributesAndData(item,null(),value.len() as u32,value.as_ptr().cast()));
            CFRelease(item);result
        }
    }
    pub fn forget()->Result<(),String>{
        let service=service();let mut item=null_mut();
        unsafe {
            let code=find(&service,null_mut(),null_mut(),&mut item);
            if code==MISSING{return Ok(())} check(code)?;
            if item.is_null(){return Err("找不到鑰匙圈項目".into());}
            let result=check(SecKeychainItemDelete(item));CFRelease(item);result
        }
    }
}
#[cfg(target_os="macos")]
pub use native::{load,save,forget};
#[cfg(not(target_os="macos"))]
pub fn load()->Result<Option<String>,String>{Err("此平台尚未支援安全的登入記憶".into())}
#[cfg(not(target_os="macos"))]
pub fn save(_: &str)->Result<(),String>{Err("此平台尚未支援安全的登入記憶".into())}
#[cfg(not(target_os="macos"))]
pub fn forget()->Result<(),String>{Err("此平台尚未支援安全的登入記憶".into())}
