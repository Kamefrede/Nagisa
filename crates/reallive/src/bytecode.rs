//! Splits scene bytecode into elements, measuring each one as libreallive's `bytecode.cc` and
//! `expression.cc` do. Expressions are skipped, not evaluated.

/// A command's 8-byte header: `#`, type, module, `u16` opcode, `u16` argument count, overload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Command {
    pub kind: u8,
    pub module: u8,
    pub opcode: u16,
    pub argc: u16,
    pub overload: u8,
}

impl Command {
    pub const fn is(self, kind: u8, module: u8, opcode: u16) -> bool {
        self.kind == kind && self.module == module && self.opcode == opcode
    }

    /// The key libreallive switches on to find commands with jump targets.
    const fn key(self) -> u32 {
        ((self.kind as u32) << 24) | ((self.module as u32) << 16) | self.opcode as u32
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Element<'a> {
    /// Separators, debug line numbers, kidoku markers and assignments.
    Other,
    /// Text to display, still quoted and escaped.
    Text(&'a [u8]),
    /// `###PRINT(expr)`: displays a string variable.
    Print,
    Command(Command, Vec<&'a [u8]>),
    /// A choice, with one string per option.
    Select(Command, Vec<&'a [u8]>),
    /// Any command that carries code offsets, with the offsets it may jump to.
    Jump(Command, Vec<usize>),
}

/// Fails with the offset of the byte that broke the walk.
pub type Walk<T> = Result<T, usize>;

const PRINT: &[u8] = b"###PRINT(";

const GOTO: [u32; 6] = [
    0x0001_0000,
    0x0001_0005,
    0x0005_0001,
    0x0005_0005,
    0x0006_0001,
    0x0006_0005,
];
const GOTO_IF: [u32; 11] = [
    0x0001_0001,
    0x0001_0002,
    0x0001_0006,
    0x0001_0007,
    0x0005_0002,
    0x0005_0006,
    0x0005_0007,
    0x0006_0000,
    0x0006_0002,
    0x0006_0006,
    0x0006_0007,
];
const GOTO_ON: [u32; 6] = [
    0x0001_0003,
    0x0001_0008,
    0x0005_0003,
    0x0005_0008,
    0x0006_0003,
    0x0006_0008,
];
const GOTO_CASE: [u32; 6] = [
    0x0001_0004,
    0x0001_0009,
    0x0005_0004,
    0x0005_0009,
    0x0006_0004,
    0x0006_0009,
];
const GOSUB_WITH: [u32; 2] = [0x0001_0010, 0x0006_0010];
const SELECT: [u32; 5] = [
    0x0002_0000,
    0x0002_0001,
    0x0002_0002,
    0x0002_0003,
    0x0002_0010,
];

/// Every element of a scene with its offset, in code order.
pub fn elements(code: &[u8]) -> Walk<Vec<(usize, Element<'_>)>> {
    let mut walker = Walker { code, at: 0 };
    let mut out = Vec::new();
    while walker.at < code.len() {
        let at = walker.at;
        out.push((at, walker.element()?));
    }
    Ok(out)
}

const fn is_lead_byte(byte: u8) -> bool {
    matches!(byte, 0x81..=0x9F | 0xE0..=0xEF)
}

struct Walker<'a> {
    code: &'a [u8],
    at: usize,
}

impl<'a> Walker<'a> {
    fn byte(&self, at: usize) -> Walk<u8> {
        self.code.get(at).copied().ok_or(at)
    }

    fn target(&self, at: usize) -> Walk<usize> {
        let bytes = self.code.get(at..at + 4).ok_or(at)?;
        let target = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        usize::try_from(target).map_err(|_| at)
    }

    fn expect(&self, at: usize, byte: u8) -> Walk<()> {
        if self.byte(at)? == byte {
            Ok(())
        } else {
            Err(at)
        }
    }

    fn element(&mut self) -> Walk<Element<'a>> {
        let start = self.at;
        let (element, end) = match self.byte(start)? {
            0 | b',' => (Element::Other, start + 1),
            b'\n' | b'@' | b'!' => (Element::Other, start + 3),
            b'$' => {
                let target = start + self.term(start)?;
                (Element::Other, target + 2 + self.expression(target + 2)?)
            }
            b'#' if self.code[start..].starts_with(PRINT) => {
                let close = start + PRINT.len() + self.expression(start + PRINT.len())?;
                self.expect(close, b')')?;
                (Element::Print, close + 1)
            }
            b'#' => self.command(start)?,
            _ => {
                let end = self.text_end(start);
                (Element::Text(&self.code[start..end]), end)
            }
        };
        if end > self.code.len() {
            return Err(self.code.len());
        }
        self.at = end;
        Ok(element)
    }

    fn command(&self, start: usize) -> Walk<(Element<'a>, usize)> {
        let header = self.code.get(start..start + 8).ok_or(start)?;
        let command = Command {
            kind: header[1],
            module: header[2],
            opcode: u16::from_le_bytes([header[3], header[4]]),
            argc: u16::from_le_bytes([header[5], header[6]]),
            overload: header[7],
        };
        let key = command.key();
        let mut at = start + 8;
        let jump = |targets| Element::Jump(command, targets);
        if GOTO.contains(&key) {
            return Ok((jump(vec![self.target(at)?]), at + 4));
        }
        if GOTO_IF.contains(&key) {
            self.expect(at, b'(')?;
            at += 1 + self.expression(at + 1)?;
            self.expect(at, b')')?;
            return Ok((jump(vec![self.target(at + 1)?]), at + 5));
        }
        if GOTO_ON.contains(&key) {
            at += self.expression(at)?;
            self.expect(at, b'{')?;
            at += 1;
            let mut targets = Vec::new();
            for _ in 0..command.argc {
                targets.push(self.target(at)?);
                at += 4;
            }
            self.expect(at, b'}')?;
            return Ok((jump(targets), at + 1));
        }
        if GOTO_CASE.contains(&key) {
            at += self.expression(at)?;
            self.expect(at, b'{')?;
            at += 1;
            let mut targets = Vec::new();
            for _ in 0..command.argc {
                self.expect(at, b'(')?;
                if self.byte(at + 1)? == b')' {
                    at += 1;
                } else {
                    at += 1 + self.expression(at + 1)?;
                    self.expect(at, b')')?;
                }
                targets.push(self.target(at + 1)?);
                at += 5;
            }
            self.expect(at, b'}')?;
            return Ok((jump(targets), at + 1));
        }
        if GOSUB_WITH.contains(&key) {
            if self.byte(at)? == b'(' {
                at += 1;
                while self.byte(at)? != b')' {
                    at += self.data(at)?;
                }
                at += 1;
            }
            return Ok((jump(vec![self.target(at)?]), at + 4));
        }
        if SELECT.contains(&key) {
            return self.select(command, at);
        }
        let mut params = Vec::new();
        if self.byte(at).ok() == Some(b'(') {
            at += 1;
            while self.byte(at)? != b')' {
                let len = self.data(at)?;
                params.push(&self.code[at..at + len]);
                at += len;
            }
            at += 1;
        }
        Ok((Element::Command(command, params), at))
    }

    fn select(&self, command: Command, mut at: usize) -> Walk<(Element<'a>, usize)> {
        if self.byte(at)? == b'(' {
            at += self.expression(at)?;
        }
        self.expect(at, b'{')?;
        at += 1;
        if self.byte(at)? == b'\n' {
            at += 3;
        }
        let mut options = Vec::new();
        for _ in 0..command.argc {
            while self.byte(at)? == b',' {
                at += 1;
            }
            if self.byte(at)? == b'(' {
                at = self.select_conditions(at + 1)?;
            }
            let len = self.string(at)?;
            options.push(&self.code[at..at + len]);
            at += len;
            self.expect(at, b'\n')?;
            at += 3;
        }
        while self.byte(at)? == b'\n' {
            at += 3;
        }
        self.expect(at, b'}')?;
        Ok((Element::Select(command, options), at + 1))
    }

    /// Skips an option's `(cond effect arg ...)` list, from just after its `(`.
    fn select_conditions(&self, mut at: usize) -> Walk<usize> {
        while self.byte(at)? != b')' {
            if self.byte(at)? == b'(' {
                at += self.expression(at)?;
            }
            let effect = self.byte(at)?;
            at += 1;
            let next = self.byte(at)?;
            if !matches!(effect, b'2' | b'3') && next != b')' && !next.is_ascii_digit() {
                at += self.expression(at)?;
            }
        }
        Ok(at + 1)
    }

    /// libreallive's `TextoutElement`: runs until a byte that starts another element, outside
    /// quotes.
    fn text_end(&self, start: usize) -> usize {
        let code = self.code;
        let mut end = start;
        let mut quoted = false;
        while end < code.len() {
            if quoted {
                quoted = code[end] != b'"';
                if code[end] == b'\\' && code.get(end + 1) == Some(&b'"') {
                    end += 1;
                }
            } else {
                if code[end] == b',' {
                    end += 1;
                }
                let Some(&byte) = code.get(end) else { break };
                quoted = byte == b'"';
                if matches!(byte, 0 | b'#' | b'$' | b'\n' | b'@' | b'!') {
                    break;
                }
            }
            end += if code.get(end).copied().is_some_and(is_lead_byte) {
                2
            } else {
                1
            };
        }
        end.min(code.len())
    }

    fn token(&self, at: usize) -> Walk<usize> {
        if self.byte(at)? != b'$' {
            return Ok(0);
        }
        if self.byte(at + 1)? == 0xFF {
            return Ok(6);
        }
        if self.byte(at + 2)? != b'[' {
            return Ok(2);
        }
        Ok(4 + self.expression(at + 3)?)
    }

    fn term(&self, at: usize) -> Walk<usize> {
        match self.byte(at)? {
            b'(' => Ok(2 + self.expression(at + 1)?),
            b'\\' => Ok(2 + self.term(at + 2)?),
            _ => self.token(at),
        }
    }

    fn arithmetic(&self, at: usize) -> Walk<usize> {
        let lhs = self.term(at)?;
        if self.byte(at + lhs)? == b'\\' {
            return Ok(lhs + 2 + self.arithmetic(at + lhs + 2)?);
        }
        Ok(lhs)
    }

    fn condition(&self, at: usize) -> Walk<usize> {
        let lhs = self.arithmetic(at)?;
        if self.byte(at + lhs)? == b'\\' && (0x28..=0x2D).contains(&self.byte(at + lhs + 1)?) {
            return Ok(lhs + 2 + self.arithmetic(at + lhs + 2)?);
        }
        Ok(lhs)
    }

    fn and(&self, at: usize) -> Walk<usize> {
        let lhs = self.condition(at)?;
        if self.byte(at + lhs)? == b'\\' && self.byte(at + lhs + 1)? == b'<' {
            return Ok(lhs + 2 + self.and(at + lhs + 2)?);
        }
        Ok(lhs)
    }

    fn expression(&self, at: usize) -> Walk<usize> {
        let lhs = self.and(at)?;
        if self.byte(at + lhs)? == b'\\' && self.byte(at + lhs + 1)? == b'=' {
            return Ok(lhs + 2 + self.expression(at + lhs + 2)?);
        }
        Ok(lhs)
    }

    /// libreallive's `NextString`: a run of quoted or bare string bytes.
    fn string(&self, start: usize) -> Walk<usize> {
        let mut end = start;
        let mut quoted = false;
        let unescaped_quote = |at: usize| {
            self.code.get(at) == Some(&b'"') && (at == start || self.code[at - 1] != b'\\')
        };
        loop {
            let byte = self.byte(end)?;
            if quoted {
                quoted = !unescaped_quote(end);
                if !quoted && self.byte(end - 1)? != b'\\' {
                    end += 1;
                    break;
                }
            } else {
                quoted = unescaped_quote(end);
                if self.code[end..].starts_with(PRINT) {
                    end += PRINT.len();
                    end += 1 + self.expression(end)?;
                    continue;
                }
                let bare = is_lead_byte(byte)
                    || byte.is_ascii_alphanumeric()
                    || matches!(byte, b' ' | b'?' | b'_' | b'"' | b'\\');
                if !bare {
                    break;
                }
            }
            end += if is_lead_byte(byte) { 2 } else { 1 };
        }
        Ok(end - start)
    }

    /// libreallive's `NextData`: one command parameter.
    fn data(&self, at: usize) -> Walk<usize> {
        let byte = self.byte(at)?;
        match byte {
            b',' => return Ok(1 + self.data(at + 1)?),
            b'\n' => return Ok(3 + self.data(at + 3)?),
            _ => {}
        }
        let stringy = is_lead_byte(byte)
            || byte.is_ascii_uppercase()
            || byte.is_ascii_digit()
            || matches!(byte, b' ' | b'?' | b'_' | b'"');
        if stringy {
            return self.string(at);
        }
        if byte != b'a' && byte != b'(' {
            return self.expression(at);
        }
        let mut end = at;
        if byte == b'a' {
            end += 2;
            if self.byte(end)? == b'a' {
                end += 2;
            }
            if self.byte(end)? != b'(' {
                return Ok(end + self.data(end)? - at);
            }
        }
        end += 1;
        while self.byte(end)? != b')' {
            end += self.data(end)?;
        }
        end += 1;
        if self.byte(end)? == b'\\' {
            end += self.expression(end)?;
        }
        Ok(end - at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(value: i32) -> Vec<u8> {
        let mut bytes = vec![b'$', 0xFF];
        bytes.extend_from_slice(&value.to_le_bytes());
        bytes
    }

    #[test]
    fn walks_text_commands_and_assignments() {
        let mut code = b"\n\x01\x00@\x02\x00\x81y\x8f\x48\x81z\"Hi, \\\"you\\\".\"".to_vec();
        code.extend_from_slice(b"#\x00\x03\x11\x00\x00\x00\x00");
        // intA[5] = 7
        code.extend_from_slice(b"$\x00[");
        code.extend_from_slice(&int(5));
        code.extend_from_slice(b"]\\\x1e");
        code.extend_from_slice(&int(7));
        // farcall(9820, 42)
        code.extend_from_slice(b"#\x00\x01\x0c\x00\x02\x00\x01(");
        code.extend_from_slice(&int(9820));
        code.extend_from_slice(&int(42));
        code.push(b')');
        let elements: Vec<Element<'_>> = elements(&code)
            .unwrap()
            .into_iter()
            .map(|(_, element)| element)
            .collect();
        assert_eq!(elements.len(), 6);
        assert_eq!(
            elements[2],
            Element::Text(b"\x81y\x8f\x48\x81z\"Hi, \\\"you\\\".\"")
        );
        let Element::Command(pause, params) = &elements[3] else {
            panic!("{:?}", elements[3]);
        };
        assert!(pause.is(0, 3, 17) && params.is_empty());
        assert_eq!(elements[4], Element::Other);
        let Element::Command(farcall, params) = &elements[5] else {
            panic!("{:?}", elements[5]);
        };
        assert!(farcall.is(0, 1, 12));
        assert_eq!(params, &[int(9820).as_slice(), int(42).as_slice()]);
    }

    #[test]
    fn walks_selects_and_jumps() {
        let mut code =
            b"#\x00\x02\x01\x00\x02\x00\x00{\n\x01\x00\"Yes\"\n\x02\x00No\n\x03\x00}".to_vec();
        code.extend_from_slice(b"#\x00\x01\x00\x00\x00\x00\x00\x10\x00\x00\x00");
        let elements = elements(&code).unwrap();
        let (0, Element::Select(_, options)) = &elements[0] else {
            panic!("{:?}", elements[0]);
        };
        assert_eq!(options, &[b"\"Yes\"".as_slice(), b"No".as_slice()]);
        let (goto_at, Element::Jump(goto, targets)) = &elements[1] else {
            panic!("{:?}", elements[1]);
        };
        assert_eq!(*goto_at, code.len() - 12);
        assert!(goto.is(0, 1, 0));
        assert_eq!(targets, &[0x10]);
    }

    #[test]
    fn rejects_a_truncated_element() {
        assert!(elements(b"#\x00\x01\x0c\x00\x02\x00\x01($\xff").is_err());
    }
}
