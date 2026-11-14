//! 只读 `.torrent` 顶层字典里的 tracker，够拼磁力就行。

use crate::SourceError;

pub(crate) fn trackers(bytes: &[u8]) -> Result<Vec<String>, SourceError> {
    let mut cursor = Cursor {
        data: bytes,
        pos: 0,
    };
    let mut found = Vec::new();

    cursor.expect(b'd')?;
    while !cursor.peek(b'e')? {
        let key = cursor.string()?.to_owned();
        match key.as_str() {
            "announce" => found.push(cursor.string()?.to_owned()),
            "announce-list" => read_announce_list(&mut cursor, &mut found)?,
            _ => cursor.skip_value()?,
        }
    }
    cursor.expect(b'e')?;

    found.retain(|tracker| !tracker.trim().is_empty());
    found.dedup();
    Ok(found)
}

fn read_announce_list(cursor: &mut Cursor<'_>, found: &mut Vec<String>) -> Result<(), SourceError> {
    cursor.expect(b'l')?;
    while !cursor.peek(b'e')? {
        cursor.expect(b'l')?;
        while !cursor.peek(b'e')? {
            found.push(cursor.string()?.to_owned());
        }
        cursor.expect(b'e')?;
    }
    cursor.expect(b'e')?;
    Ok(())
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn byte(&mut self) -> Result<u8, SourceError> {
        let byte = *self
            .data
            .get(self.pos)
            .ok_or_else(|| SourceError::Parse("种子数据提前结束".to_owned()))?;
        self.pos += 1;
        Ok(byte)
    }

    fn peek(&self, expected: u8) -> Result<bool, SourceError> {
        self.data
            .get(self.pos)
            .map(|byte| *byte == expected)
            .ok_or_else(|| SourceError::Parse("种子数据提前结束".to_owned()))
    }

    fn expect(&mut self, expected: u8) -> Result<(), SourceError> {
        let byte = self.byte()?;
        if byte == expected {
            Ok(())
        } else {
            Err(SourceError::Parse(format!(
                "种子字段格式错误：期望 {}，实际 {}",
                expected as char, byte as char
            )))
        }
    }

    fn string(&mut self) -> Result<&'a str, SourceError> {
        let bytes = self.bytes()?;
        std::str::from_utf8(bytes).map_err(|err| SourceError::Parse(err.to_string()))
    }

    fn bytes(&mut self) -> Result<&'a [u8], SourceError> {
        let start = self.pos;
        let mut length = 0usize;
        loop {
            let byte = self.byte()?;
            if byte == b':' {
                break;
            }
            if !byte.is_ascii_digit() {
                return Err(SourceError::Parse("种子字符串长度无效".to_owned()));
            }
            length = length
                .checked_mul(10)
                .and_then(|value| value.checked_add(usize::from(byte - b'0')))
                .ok_or_else(|| SourceError::Parse("种子字符串过长".to_owned()))?;
        }
        if self.pos - start > 12 {
            return Err(SourceError::Parse("种子字符串长度无效".to_owned()));
        }
        let end = self.pos.saturating_add(length);
        let bytes = self
            .data
            .get(self.pos..end)
            .ok_or_else(|| SourceError::Parse("种子字符串越界".to_owned()))?;
        self.pos = end;
        Ok(bytes)
    }

    fn skip_value(&mut self) -> Result<(), SourceError> {
        match self.byte()? {
            b'i' => {
                while self.byte()? != b'e' {}
                Ok(())
            }
            b'l' => {
                while !self.peek(b'e')? {
                    self.skip_value()?;
                }
                self.expect(b'e')
            }
            b'd' => {
                while !self.peek(b'e')? {
                    self.skip_value()?;
                    self.skip_value()?;
                }
                self.expect(b'e')
            }
            b'0'..=b'9' => {
                self.pos -= 1;
                self.bytes()?;
                Ok(())
            }
            byte => Err(SourceError::Parse(format!(
                "未知的种子字段类型：{}",
                byte as char
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn benc(text: &str) -> String {
        format!("{}:{}", text.len(), text)
    }

    #[test]
    fn reads_announce_and_list() {
        let primary = "https://tracker.example/announce";
        let backup = "udp://backup.example:1337/announce";
        let body = format!(
            "d8:announce{}13:announce-listll{}el{}eee",
            benc(primary),
            benc(primary),
            benc(backup)
        );
        let found = trackers(body.as_bytes()).expect("应能解析 tracker");
        assert_eq!(found, vec![primary, backup]);
    }

    #[test]
    fn rejects_truncated_data() {
        assert!(trackers(b"d8:announce").is_err());
    }

    #[test]
    fn skips_binary_values() {
        let primary = "https://tracker.example/announce";
        let pieces = "x".repeat(20);
        let body = format!(
            "d8:announce{}4:infod6:pieces{}ee",
            benc(primary),
            benc(&pieces)
        );
        let found = trackers(body.as_bytes()).expect("二进制字段不应影响 tracker 解析");
        assert_eq!(found, vec![primary]);
    }
}
