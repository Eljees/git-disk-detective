use super::*;

fn args(input: &[&str]) -> Vec<OsString> {
    input.iter().map(OsString::from).collect()
}

#[test]
fn explicit_path_defaults_to_text() {
    assert_eq!(
        parse(args(&["demo"])),
        Ok(Options::Inspect {
            repository: PathBuf::from("demo"),
            output: Output::Text
        })
    );
}

#[test]
fn explicit_text_format_is_distinct_from_extra_arguments() {
    assert_eq!(
        parse(args(&["demo", "--output", "text"])),
        Ok(Options::Inspect {
            repository: PathBuf::from("demo"),
            output: Output::Text
        })
    );
}

#[test]
fn json_format_preserves_paths_with_spaces_as_one_token() {
    assert_eq!(
        parse(args(&["/tmp/synthetic project", "--output", "json"])),
        Ok(Options::Inspect {
            repository: PathBuf::from("/tmp/synthetic project"),
            output: Output::Json
        })
    );
}

#[test]
fn html_format_never_requires_an_output_file_or_browser() {
    assert_eq!(
        parse(args(&["relative", "--output", "html"])),
        Ok(Options::Inspect {
            repository: PathBuf::from("relative"),
            output: Output::Html
        })
    );
}

#[test]
fn help_and_its_short_flag_are_read_free_modes() {
    assert_eq!(parse(args(&["--help"])), Ok(Options::Help));
    assert_eq!(parse(args(&["-h"])), Ok(Options::Help));
    let text = render(Options::Help).unwrap();
    assert!(text.contains("No repository discovery"));
    assert!(text.contains("do not estimate recoverable"));
}

#[test]
fn version_and_short_version_have_no_inspection_side_effects() {
    assert_eq!(parse(args(&["--version"])), Ok(Options::Version));
    assert_eq!(parse(args(&["-V"])), Ok(Options::Version));
    assert_eq!(
        render(Options::Version).unwrap(),
        concat!("git-disk-detective ", env!("CARGO_PKG_VERSION"), "\n")
    );
}

#[test]
fn zero_arguments_do_not_fall_back_to_cwd_discovery() {
    assert_eq!(
        parse(args(&[])),
        Err("provide an explicit repository path; use --help for usage")
    );
}

#[test]
fn empty_argument_is_not_treated_as_current_directory() {
    assert!(parse(args(&[""])).is_err());
}

#[test]
fn stdin_shorthand_does_not_open_an_unspecified_location() {
    assert!(parse(args(&["-"])).is_err());
}

#[test]
fn help_or_version_cannot_silently_ignore_a_repo_argument() {
    assert!(parse(args(&["--help", "repo"])).is_err());
    assert!(parse(args(&["--version", "repo"])).is_err());
}

#[test]
fn foreign_git_options_are_not_forwarded_for_acting_on_repos() {
    for input in [
        vec!["--work-tree", "/private"],
        vec!["demo", "--exec", "git"],
        vec!["demo", "--global"],
    ] {
        assert!(parse(args(&input)).is_err());
    }
}

#[test]
fn repeated_format_flag_is_ambiguous_and_rejected() {
    assert_eq!(
        parse(args(&["repo", "--output", "html", "--output", "json"])),
        Err("unexpected additional arguments")
    );
}

#[test]
fn missing_and_wrong_format_have_no_contains_untrusted_echo() {
    assert_eq!(
        parse(args(&["repo", "--output"])),
        Err("--output requires text, json, or html")
    );
    assert_eq!(
        parse(args(&["repo", "--output", "sensitive-format-canary"])),
        Err("--output requires text, json, or html")
    );
}

#[test]
fn second_positional_path_is_not_scanned_as_an_extra_repository() {
    assert!(parse(args(&["repo", "second"])).is_err());
}

#[test]
fn dasherized_local_directory_can_be_selected_by_explicit_relative_path() {
    assert_eq!(
        parse(args(&["./-fixtures"])),
        Ok(Options::Inspect {
            repository: PathBuf::from("./-fixtures"),
            output: Output::Text
        })
    );
}

#[test]
fn parser_preserves_unicode_inputs_without_normalization() {
    let value = "source-e\u{301}-例";
    let mode = parse(args(&[value])).unwrap();
    assert_eq!(
        mode,
        Options::Inspect {
            repository: PathBuf::from(value),
            output: Output::Text
        }
    );
    assert_ne!(
        mode,
        Options::Inspect {
            repository: PathBuf::from("source-é-例"),
            output: Output::Text
        }
    );
}

#[cfg(unix)]
#[test]
fn non_utf8_repo_path_is_kept_as_an_os_path_and_not_lossily_rewritten() {
    use std::os::unix::ffi::OsStringExt;
    let repository = OsString::from_vec(b"capture-\xff".to_vec());
    let mode = parse(vec![repository.clone(), "--output".into(), "json".into()]).unwrap();
    assert_eq!(
        mode,
        Options::Inspect {
            repository: PathBuf::from(repository),
            output: Output::Json
        }
    );
}
