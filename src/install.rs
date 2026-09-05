use std::env;
use std::fs;
use anyhow::{Result, Context};
use std::process::Command;

pub fn install() -> Result<()> {
    let current_exe = env::current_exe()?;
    
    let mut target_dir = dirs::data_local_dir().context("Could not find local data dir")?;
    target_dir.push("RustTube");
    target_dir.push("bin");
    
    fs::create_dir_all(&target_dir)?;
    
    let mut target_exe = target_dir.clone();
    target_exe.push(current_exe.file_name().unwrap());
    
    // Copy the executable over (works for install and update)
    fs::copy(&current_exe, &target_exe)?;
    println!("Successfully installed/updated executable at {}", target_exe.display());
    
    #[cfg(windows)]
    add_to_path_windows(&target_dir)?;
    
    #[cfg(not(windows))]
    println!("Please manually add {} to your PATH.", target_dir.display());
    
    Ok(())
}

#[cfg(windows)]
fn add_to_path_windows(dir: &std::path::Path) -> Result<()> {
    let dir_str = dir.to_str().unwrap();
    let escaped_dir = dir_str.replace("\\", "\\\\");
    
    // Use PowerShell to safely append to the User PATH environment variable
    let ps_cmd = format!(
        "$path = [Environment]::GetEnvironmentVariable('PATH', 'User'); \
        if ($path -notmatch '{}') {{ \
            [Environment]::SetEnvironmentVariable('PATH', $path + ';{}', 'User'); \
            Write-Host 'Successfully added {} to PATH. You may need to restart your terminal.'; \
        }} else {{ \
            Write-Host 'Directory is already in PATH.'; \
        }}",
        escaped_dir, dir_str, dir_str
    );
    
    let _status = Command::new("powershell")
        .arg("-NoProfile")
        .arg("-Command")
        .arg(&ps_cmd)
        .status()?;
        
    Ok(())
}
