//! Binary account formats for the new devnet. Legacy account types use a different codec.
mod address;
mod business;
mod envelope;
mod row;
pub use address::*;
pub use business::*;
pub use envelope::*;
use postfiat_crypto_provider::signature::SignatureScheme;
pub use row::*;

pub const ROOT: SignatureScheme = SignatureScheme::SlhDsaSha2_256s;
pub const EVERYDAY: SignatureScheme = SignatureScheme::MlDsa87;
pub const CONTEXT: &[u8] = b"postfiat-l1-v2/tx/v2";
pub type Result<T> = std::result::Result<T, &'static str>;

fn field(out: &mut Vec<u8>, value: &[u8]) -> Result<()> {
    let len = u32::try_from(value.len()).map_err(|_| "oversize field")?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(value);
    Ok(())
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n).ok_or("short field")?;
        self.0 = rest;
        Ok(head)
    }
    fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| "short fixed field")
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.fixed::<1>()?[0])
    }
    fn expect(&mut self, value: u8) -> Result<()> {
        if self.byte()? != value {
            return Err("unexpected tag");
        }
        Ok(())
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_be_bytes(self.fixed()?))
    }
    fn len(&mut self) -> Result<usize> {
        Ok(u32::from_be_bytes(self.fixed()?) as usize)
    }
    fn field(&mut self) -> Result<&'a [u8]> {
        let n = self.len()?;
        self.take(n)
    }
    fn exact(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.len()? != n {
            return Err("incorrect field length");
        }
        self.take(n)
    }
    fn scheme(&mut self, scheme: SignatureScheme) -> Result<()> {
        let name = scheme.algorithm_id().as_bytes();
        if self.exact(name.len())? != name {
            return Err("incorrect scheme");
        }
        Ok(())
    }
    fn end(self) -> Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err("trailing bytes")
        }
    }
}
