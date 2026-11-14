#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RangeError {
    Unsatisfiable,
}

/// 解析单段 `Range`；返回闭区间 `(start, end)`。
///
/// 多段范围只取第一段：mpv / ffmpeg 播放本地文件时只需要单段。
pub(crate) fn parse_range(header: &str, len: u64) -> Result<Option<(u64, u64)>, RangeError> {
    if len == 0 {
        return Err(RangeError::Unsatisfiable);
    }
    let value = header.trim();
    let value = value
        .get(..6)
        .filter(|prefix| prefix.eq_ignore_ascii_case("bytes="))
        .map(|_| &value[6..])
        .ok_or(RangeError::Unsatisfiable)?;
    let first = value.split(',').next().unwrap_or_default().trim();
    let (start, end) = first.split_once('-').ok_or(RangeError::Unsatisfiable)?;
    let start = start.trim();
    let end = end.trim();

    if start.is_empty() {
        let suffix: u64 = end.parse().map_err(|_| RangeError::Unsatisfiable)?;
        if suffix == 0 {
            return Err(RangeError::Unsatisfiable);
        }
        let start = len.saturating_sub(suffix);
        return Ok(Some((start, len - 1)));
    }

    let start: u64 = start.parse().map_err(|_| RangeError::Unsatisfiable)?;
    if start >= len {
        return Err(RangeError::Unsatisfiable);
    }
    let end = if end.is_empty() {
        len - 1
    } else {
        end.parse::<u64>()
            .map_err(|_| RangeError::Unsatisfiable)?
            .min(len - 1)
    };
    if end < start {
        return Err(RangeError::Unsatisfiable);
    }
    Ok(Some((start, end)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_explicit_and_open_ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Ok(Some((0, 99))));
        assert_eq!(parse_range("bytes=500-", 1000), Ok(Some((500, 999))));
        assert_eq!(parse_range("bytes=-100", 1000), Ok(Some((900, 999))));
        assert_eq!(parse_range("bytes=0-99999", 1000), Ok(Some((0, 999))));
    }

    #[test]
    fn ignores_extra_ranges() {
        assert_eq!(parse_range("bytes=0-99,200-299", 1000), Ok(Some((0, 99))));
    }

    #[test]
    fn rejects_unsatisfiable_ranges() {
        assert_eq!(
            parse_range("bytes=1000-", 1000),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_range("bytes=9-2", 1000),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_range("bytes=-0", 1000),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(
            parse_range("items=0-1", 1000),
            Err(RangeError::Unsatisfiable)
        );
        assert_eq!(parse_range("bytes=0-1", 0), Err(RangeError::Unsatisfiable));
    }
}
