//! What the README copies from other files.

use std::fs;

#[test]
fn the_readme_shows_the_example_files_as_they_are() {
    let readme = fs::read_to_string("README.md").unwrap();
    for path in ["examples/config/default.toml", "examples/config/prod.toml"] {
        let (_, block) = readme.split_once(&format!("# {path}")).unwrap();
        let (shown, _) = block.split_once("```").unwrap();
        assert_eq!(shown.trim_start(), fs::read_to_string(path).unwrap());
    }
}
