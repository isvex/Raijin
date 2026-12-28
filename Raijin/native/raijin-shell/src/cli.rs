// The profile folder named on the command line (`--data-dir <folder>`), shared by the browser, `--apply-update` and
// `--background-update`. Omitted: None, and the caller uses the ordinary profile. Present: it must name an absolute folder;
// a missing, blank, option-like (`--data-dir --private`) or relative value is refused before any profile work, so a malformed
// launch never falls back to the working directory or to the personal profile.
use std::path::PathBuf;

pub const INVALID_DATA_DIR: i32 = 2;

pub fn data_dir(args: &[String]) -> Result<Option<PathBuf>, &'static str> {
    let Some(i) = args.iter().position(|a| a == "--data-dir") else { return Ok(None) };
    let Some(value) = args.get(i + 1) else { return Err("--data-dir needs a folder.") };
    if value.trim().is_empty() { return Err("--data-dir was given an empty folder.") }
    if value.starts_with("--") { return Err("--data-dir needs a folder, not another option.") }
    let path = PathBuf::from(value);
    if !path.is_absolute() { return Err("--data-dir needs a complete folder path (for example C:\\Users\\Name\\Raijin Profile).") }
    Ok(Some(path))
}

#[cfg(test)] mod tests {
    use super::*;
    fn a(v: &[&str]) -> Vec<String> { std::iter::once("raijin.exe").chain(v.iter().copied()).map(String::from).collect() }
    #[test] fn an_omitted_option_uses_the_ordinary_profile_and_a_valid_folder_is_kept_exactly() {
        assert_eq!(data_dir(&a(&[])), Ok(None));
        assert_eq!(data_dir(&a(&["--test-open-file", "--private"])), Ok(None));
        assert_eq!(data_dir(&a(&["--data-dir", r"C:\Users\Owner\Raijin Profile"])), Ok(Some(PathBuf::from(r"C:\Users\Owner\Raijin Profile"))), "spaces are kept");
        assert_eq!(data_dir(&a(&["--data-dir", r"\\server\share\profile", "--test-open-file"])), Ok(Some(PathBuf::from(r"\\server\share\profile"))));
        assert_eq!(data_dir(&a(&["--data-dir", r"C:/Users/Owner/p"])), Ok(Some(PathBuf::from(r"C:/Users/Owner/p"))));
    }
    #[test] fn an_explicit_empty_missing_option_like_or_relative_value_is_refused() {
        for bad in [&["--data-dir"][..], &["--data-dir", ""], &["--data-dir", "   "], &["--data-dir", "--test-open-file"], &["--data-dir", "--private"],
            &["--data-dir", "profile"], &["--data-dir", r".\profile"], &["--data-dir", r"\profile"], &["--data-dir", "C:profile"], &["--test-open-file", "--data-dir"]] {
            assert!(data_dir(&a(bad)).is_err(), "{bad:?}");
        }
    }
}
