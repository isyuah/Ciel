use super::*;

pub(super) type Marks = Vec<(std::ops::Range<usize>, String)>;

pub(super) fn marks(text: &TextEdit) -> Marks {
    text.pills()
        .map(|(range, id)| (range, id.to_owned()))
        .collect()
}

pub(super) fn restore_text(body: String, marks: Marks) -> rusqlite::Result<TextEdit> {
    let mut previous = 0;
    let mut spans = Vec::with_capacity(marks.len());
    for (range, id) in marks {
        if range.start < previous
            || range.is_empty()
            || body.get(range.clone()).is_none_or(|s| s.contains('\n'))
            || !crate::references::valid(&id)
        {
            return Err(rusqlite::Error::InvalidQuery);
        }
        previous = range.end;
        spans.push(MarkRange::new(range, Mark::Pill(id)));
    }
    let mut text = TextEdit::new(body);
    text.set_marks(spans);
    Ok(text)
}

pub(super) fn attachment(row: &rusqlite::Row<'_>) -> rusqlite::Result<Attachment> {
    let path = || row.get::<_, String>(1).map(PathBuf::from);
    Ok(match row.get::<_, String>(0)?.as_str() {
        "file" => Attachment::File(path()?),
        "image" => Attachment::Image(path()?),
        "audio" => Attachment::Audio(path()?),
        "annotated" => Attachment::Annotated(
            crate::attachments::Annotated {
                name: row.get(1)?,
                output: row.get::<_, Vec<u8>>(2)?.into(),
                drawing: decode(row, 3)?,
                original: row.get::<_, Vec<u8>>(4)?.into(),
            }
            .into(),
        ),
        "clipboard" => {
            let bytes = row.get::<_, Vec<u8>>(2)?.into();
            match row.get::<_, Option<String>>(1)? {
                Some(name) => Attachment::Clipboard { name, bytes },
                None => Attachment::screenshot(bytes),
            }
        }
        _ => return Err(rusqlite::Error::InvalidQuery),
    })
}

pub(super) fn write_files(
    db: &Connection,
    key: &str,
    message: Option<i64>,
    files: &[Attachment],
) -> rusqlite::Result<()> {
    let insert_sql = if message.is_some() {
        "INSERT INTO queued_attachments(scope,position,kind,path,png,drawing,original,message_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)"
    } else {
        "INSERT INTO attachments(scope,position,kind,path,png,drawing,original) VALUES(?1,?2,?3,?4,?5,?6,?7)"
    };
    let mut insert = db.prepare_cached(&format!(
        "{insert_sql} ON CONFLICT DO UPDATE SET kind=excluded.kind,path=excluded.path,png=excluded.png,
         drawing=excluded.drawing,original=excluded.original
         WHERE kind<>excluded.kind OR path IS NOT excluded.path OR png IS NOT excluded.png
         OR drawing IS NOT excluded.drawing OR original IS NOT excluded.original"
    ))?;
    let parameter_count = insert.parameter_count();
    for (position, file) in files.iter().enumerate() {
        let mut drawing = None;
        let mut original = None;
        let (kind, path, png) = match file {
            Attachment::File(p) => ("file", Some(p.as_path()), None),
            Attachment::Image(p) => ("image", Some(p.as_path()), None),
            Attachment::Audio(p) => ("audio", Some(p.as_path()), None),
            Attachment::Annotated(image) => {
                drawing = Some(serde_json::to_string(&image.drawing).map_err(encode_error)?);
                original = Some(image.original.as_ref());
                (
                    "annotated",
                    Some(Path::new(&image.name)),
                    Some(image.output.as_ref()),
                )
            }
            Attachment::Clipboard { name, bytes } => (
                "clipboard",
                Some(std::path::Path::new(name)),
                Some(bytes.as_ref()),
            ),
        };
        let path = path.map(|p| p.to_string_lossy());
        let values = params![
            key,
            position as i64,
            kind,
            path,
            png,
            drawing,
            original,
            message
        ];
        insert.execute(&values[..parameter_count])?;
    }
    Ok(())
}

pub(super) fn encode_error(e: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(Box::new(e))
}

pub(super) fn decode<T: serde::de::DeserializeOwned>(
    row: &rusqlite::Row<'_>,
    column: usize,
) -> rusqlite::Result<T> {
    serde_json::from_str(row.get_ref(column)?.as_str()?).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(e))
    })
}
