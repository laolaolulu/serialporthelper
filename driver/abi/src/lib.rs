#![no_std]

//! 串口驱动与用户态 SDK 共享的二进制接口。

pub mod monitor;
pub mod virtual_port;

/// Windows 串口编号，确保内部代码只处理 COM1 到 COM256。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PortNumber(u16);

impl PortNumber {
    /// 最小有效串口编号。
    pub const MIN: u16 = 1;
    /// 最大有效串口编号。
    pub const MAX: u16 = 256;

    /// 校验外部传入的整数并构造串口编号。
    pub const fn new(value: u16) -> Option<Self> {
        if value >= Self::MIN && value <= Self::MAX {
            Some(Self(value))
        } else {
            None
        }
    }

    /// 返回用于 ABI 结构的原始编号。
    pub const fn get(self) -> u16 {
        self.0
    }

    /// 返回用于 257 项端口状态数组的下标。
    pub const fn index(self) -> usize {
        self.0 as usize
    }
    /// 从以零结尾的 UTF-16 `COMn` 名称解析串口编号。
    pub fn parse_utf16(name: &[u16]) -> Option<Self> {
        // 名称有效长度不包括第一个零终止符。
        let length = name.iter().position(|ch| *ch == 0).unwrap_or(name.len());
        if !(4..=6).contains(&length)
            || !name[..3]
                .iter()
                .zip([b'C', b'O', b'M'])
                .all(|(&actual, expected)| {
                    actual == expected as u16 || actual == (expected + b'a' - b'A') as u16
                })
        {
            return None;
        }

        // 逐位累积十进制编号，并用 checked 运算拒绝溢出。
        let mut value = 0u16;
        for &character in &name[3..length] {
            if !(b'0' as u16..=b'9' as u16).contains(&character) {
                return None;
            }
            value = value
                .checked_mul(10)?
                .checked_add(character - b'0' as u16)?;
        }
        Self::new(value)
    }

    /// 将串口编号写入固定长度、以零填充的 UTF-16 `COMn` 缓冲区。
    pub fn write_name<const N: usize>(self) -> [u16; N] {
        assert!(N >= 7, "COM port name buffer is too small");
        // 输出缓冲区默认清零，因此名称天然带有终止符。
        let mut output = [0u16; N];
        output[..3].copy_from_slice(&[b'C' as u16, b'O' as u16, b'M' as u16]);

        // 最多三个十进制数字，避免格式化库和动态分配。
        let value = self.get();
        let hundreds = value / 100;
        let tens = value / 10 % 10;
        let ones = value % 10;
        let mut cursor = 3;
        if hundreds != 0 {
            output[cursor] = b'0' as u16 + hundreds;
            cursor += 1;
        }
        if hundreds != 0 || tens != 0 {
            output[cursor] = b'0' as u16 + tens;
            cursor += 1;
        }
        output[cursor] = b'0' as u16 + ones;
        output
    }
}

impl TryFrom<u16> for PortNumber {
    type Error = ();

    fn try_from(value: u16) -> Result<Self, Self::Error> {
        Self::new(value).ok_or(())
    }
}

/// Windows `CTL_CODE` 的 METHOD_BUFFERED 编码。
pub const fn ctl_code(device_type: u32, function: u32, access: u32) -> u32 {
    (device_type << 16) | (access << 14) | (function << 2)
}

/// 将记录长度向上对齐到八字节边界。
pub const fn align8(value: usize) -> usize {
    (value + 7) & !7
}

/// IOCTL 不要求句柄具有额外读写权限。
pub const FILE_ANY_ACCESS: u32 = 0;
/// IOCTL 要求句柄具有读取权限。
pub const FILE_READ_DATA: u32 = 1;
/// IOCTL 要求句柄具有写入权限。
pub const FILE_WRITE_DATA: u32 = 2;

#[cfg(test)]
mod tests {
    use super::PortNumber;

    #[test]
    fn validates_port_boundaries_once() {
        assert!(PortNumber::new(0).is_none());
        assert_eq!(PortNumber::new(1).map(PortNumber::get), Some(1));
        assert_eq!(PortNumber::new(256).map(PortNumber::index), Some(256));
        assert!(PortNumber::new(257).is_none());
    }
}
