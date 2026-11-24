use crate::{app::{AppState,is_running},download_tools::{Result,err}};
use std::{fs,path::{Path,PathBuf}};

fn copy_tree(src:&Path,dst:&Path)->Result<()>{
    fs::create_dir(dst).map_err(err)?;
    for item in fs::read_dir(src).map_err(err)? {
        let entry=item.map_err(err)?;let from=entry.path();let to=dst.join(entry.file_name());
        let meta=fs::symlink_metadata(&from).map_err(err)?;
        #[cfg(windows)] {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 !=0 {return Err("This installation contains a linked folder or file. Choose a location on the same drive.".into());}
        }
        if meta.is_dir(){copy_tree(&from,&to)?;}
        else if meta.is_file(){
            fs::copy(&from,&to).map_err(err)?;
            if hilt_core::framework::sha256_file(&from).map_err(err)?!=hilt_core::framework::sha256_file(&to).map_err(err)?{
                return Err("A file changed while copying the installation. Retry after closing the game.".into());
            }
        }else{return Err("The installation contains an unsupported file type.".into());}
    }
    Ok(())
}

pub fn target(old:&Path,base:&Path)->Result<PathBuf>{
    let old_real=old.canonicalize().map_err(err)?;
    let base_real=base.canonicalize().map_err(err)?;
    let to=base.join(old.file_name().ok_or("Invalid installation path.")?);
    if base_real.starts_with(&old_real) || to.exists(){return Err("Choose another parent folder outside the current installation.".into());}
    Ok(to)
}

pub fn transfer(library:&AppState,game:&str,old:&Path,new:&Path)->Result<bool>{
    let profile=library.game(game)?;
    if !profile.exe.starts_with(old){return Err("This download does not own the installed game folder.".into());}
    if is_running(&profile.exe){return Err("Close the game before moving its installation.".into());}
    match fs::rename(old,new){
        Ok(())=>Ok(false),
        Err(e) if e.kind()==std::io::ErrorKind::CrossesDevices || e.raw_os_error()==Some(17)=>{
            let tmp=tempfile::tempdir_in(new.parent().ok_or("Missing destination.")?).map_err(err)?;
            let staged=tmp.path().join("copy");
            copy_tree(old,&staged)?;
            fs::rename(staged,new).map_err(err)?;
            Ok(true)
        }
        Err(e)=>Err(err(e))
    }
}
