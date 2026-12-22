use super::*;

/// Decodes source bytes strictly using the requested encoding or UTF-8.
fn decode_source_bytes(bytes: Vec<u8>, description: &str) -> CliResult<String> {
    decode_source_bytes_as(
        bytes,
        description,
        crate::runtime::current().source_encoding,
    )
}

pub(super) fn decode_source_bytes_as(
    bytes: Vec<u8>,
    description: &str,
    encoding: Option<&'static encoding_rs::Encoding>,
) -> CliResult<String> {
    let Some(encoding) = encoding else {
        return String::from_utf8(bytes).map_err(|source| CliError::NotUtf8 {
            description: description.to_owned(),
            source,
        });
    };
    let (decoded, _, had_errors) = encoding.decode(&bytes);
    if had_errors {
        return Err(CliError::NotValidEncoding {
            description: description.to_owned(),
            encoding: encoding.name(),
        });
    }
    Ok(decoded.into_owned())
}

pub fn read_text_file_with_limit(path: &FsPath, limit: u64) -> CliResult<String> {
    crate::runtime::check_read_path(path)?;
    let file = open_regular_input_file(path).map_err(CliError::io(format!(
        "failed to open or inspect {}",
        path.display()
    )))?;
    read_text_with_limit(file, limit, &path.display().to_string())
}

pub fn read_text_file_with_expected_target(
    path: &FsPath,
    limit: u64,
) -> CliResult<(String, ExpectedWriteTarget)> {
    crate::runtime::check_read_path(path)?;
    let file = open_regular_input_file(path).map_err(CliError::io(format!(
        "failed to open or inspect {}",
        path.display()
    )))?;
    let metadata = file.metadata().map_err(CliError::io(format!(
        "failed to inspect open input {}",
        path.display()
    )))?;
    let description = path.display().to_string();
    let bytes = read_bytes_with_limit(file, limit, &description)?;
    let expected = ExpectedWriteTarget::from_metadata_and_bytes(&metadata, &bytes)?;
    let text = decode_source_bytes(bytes, &description)?;
    Ok((text, expected))
}

pub fn open_regular_input_file(path: &FsPath) -> io::Result<fs::File> {
    if let Some(root) = &paredit_core_safety::authority::current().root_guard {
        if fs::symlink_metadata(path)?.file_type().is_symlink() {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "refusal.workspace: symlink",
            ));
        }
        let file = root.open(path)?;
        if !file.metadata()?.is_file() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "refusing non-regular input",
            ));
        }
        return Ok(file);
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC | libc::O_NOFOLLOW);
    }
    let file = options
        .open(path)
        .map_err(|error| describe_refused_input_link(path, error))?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            format!("refusing non-regular input file {}", path.display()),
        ));
    }
    Ok(file)
}

fn describe_refused_input_link(path: &FsPath, error: io::Error) -> io::Error {
    if fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return io::Error::new(
            ErrorKind::InvalidInput,
            format!(
                "refusing to read symlink {} (pass the path it resolves to)",
                path.display()
            ),
        );
    }
    error
}

fn read_input(file: Option<PathBuf>) -> CliResult<SourceInput> {
    match file {
        Some(path) => {
            // Every multi-file command reaches its files through here, so one
            // event at this point gives per-file progress across the tool
            // without any command's loop knowing progress exists.
            crate::progress::file_read(&path);
            let text = read_text_file_with_limit(&path, max_source_input_bytes())?;
            Ok(SourceInput {
                text,
                file: Some(path),
            })
        }
        None => {
            let mut stdin = io::stdin();
            if stdin.is_terminal() {
                return Err(ArgumentError::NoInput.into());
            }
            let text = read_text_with_limit(&mut stdin, max_source_input_bytes(), "stdin")?;
            Ok(SourceInput { text, file: None })
        }
    }
}

pub fn read_input_and_dialect(
    file: Option<PathBuf>,
    explicit: Option<DialectArg>,
) -> CliResult<(SourceInput, Dialect)> {
    let input = read_input(file)?;
    let dialect = crate::shared::detect_dialect(&input, explicit);
    Ok((input, dialect))
}

pub fn check_deadline_for_read(file: Option<&FsPath>) -> CliResult<()> {
    let deadline = paredit_core_safety::deadline::effective();
    if !deadline.is_armed() {
        return Ok(());
    }
    let scope = match file {
        Some(path) => format!("reading {}", path.display()),
        None => "reading stdin".to_owned(),
    };
    let completed = READS_COMPLETED.fetch_add(1, Ordering::Relaxed);
    deadline
        .check(scope, usize::try_from(completed).unwrap_or(usize::MAX))
        .map_err(CliError::from)
}

pub fn read_input_dialect_and_tree(
    file: Option<PathBuf>,
    explicit: Option<DialectArg>,
) -> CliResult<(SourceInput, Dialect, SyntaxTree)> {
    check_deadline_for_read(file.as_deref())?;
    let (input, dialect) = read_input_and_dialect(file, explicit)?;
    let tree = parse_document(&input, dialect)?;
    Ok((input, dialect, tree))
}

pub fn read_input_dialect_tree_and_expected_target(
    file: PathBuf,
    explicit: Option<DialectArg>,
) -> CliResult<(SourceInput, Dialect, SyntaxTree, ExpectedWriteTarget)> {
    check_deadline_for_read(Some(file.as_path()))?;
    // Every multi-file command reaches its files through here, so one
    // event at this point gives per-file progress across the tool
    // without any command's loop knowing progress exists.
    crate::progress::file_read(&file);
    let (text, expected) = read_text_file_with_expected_target(&file, max_source_input_bytes())?;
    let input = SourceInput {
        text,
        file: Some(file),
    };
    let dialect = crate::shared::detect_dialect(&input, explicit);
    let tree = parse_document(&input, dialect)?;
    Ok((input, dialect, tree, expected))
}

pub fn parse_document(input: &SourceInput, dialect: Dialect) -> CliResult<SyntaxTree> {
    SyntaxTree::parse_with_dialect(&input.text, dialect).map_err(|error| {
        let location = parse_error_line_column(&input.text, &error);
        let source = match input.file.as_deref() {
            Some(path) => path.display().to_string(),
            None => "stdin".to_owned(),
        };
        CliError::Parse {
            origin: source,
            location,
            source: error,
        }
    })
}

fn parse_error_line_column(text: &str, error: &ParseError) -> String {
    let position = error.position();
    let clamped = position.min(text.len());
    let line = text[..clamped]
        .bytes()
        .filter(|byte| *byte == b'\n')
        .count()
        + 1;
    let column = match text[..clamped].rfind('\n') {
        Some(newline) => clamped - newline,
        None => clamped + 1,
    };
    format!("line {line}, column {column}")
}

pub fn read_file_or_empty(path: &FsPath) -> CliResult<(SourceInput, bool)> {
    match open_regular_input_file(path) {
        Ok(file) => Ok((
            SourceInput {
                text: read_text_with_limit(
                    file,
                    max_source_input_bytes(),
                    &path.display().to_string(),
                )?,
                file: Some(path.to_path_buf()),
            },
            true,
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok((
            SourceInput {
                text: String::new(),
                file: Some(path.to_path_buf()),
            },
            false,
        )),
        Err(error) => {
            Err(error).map_err(CliError::io(format!("failed to read {}", path.display())))
        }
    }
}

pub fn read_text_with_limit(reader: impl Read, limit: u64, description: &str) -> CliResult<String> {
    decode_source_bytes(
        read_bytes_with_limit(reader, limit, description)?,
        description,
    )
}

fn read_bytes_with_limit(reader: impl Read, limit: u64, description: &str) -> CliResult<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(CliError::io(format!("failed to read {description}")))?;
    if bytes.len() as u64 > limit {
        return Err(IoRefusal::InputTooLarge {
            description: description.to_owned(),
            limit,
        }
        .into());
    }
    Ok(bytes)
}
