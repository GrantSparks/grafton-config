//! Takes text from Python without losing any of it.

use std::ffi::OsString;

use pyo3::{prelude::*, types::PyString};

/// Text for the crate, which rejects it if it is needed and not valid Unicode. An error from Python
/// would come before anything is known about that, and it would keep the whole text.
pub struct Text(OsString);

impl FromPyObject<'_, '_> for Text {
    type Error = PyErr;

    fn extract(text: Borrowed<'_, '_, PyAny>) -> PyResult<Self> {
        let text = text.cast::<PyString>()?;
        let valid = text.to_str().map(OsString::from);
        valid.or_else(|_| with_surrogates(&text)).map(Self)
    }
}

impl From<Text> for OsString {
    fn from(text: Text) -> Self {
        text.0
    }
}

/// Converts text with surrogates. Python puts one in place of each byte that it cannot decode, and
/// this restores the byte. With any other surrogate, the result is not valid either.
#[cfg(unix)]
fn with_surrogates(text: &Bound<'_, PyString>) -> PyResult<OsString> {
    use std::os::unix::ffi::OsStringExt;

    let encode = |errors| text.call_method1("encode", ("utf-8", errors));
    let bytes = encode("surrogateescape").or_else(|_| encode("surrogatepass"))?;
    Ok(OsString::from_vec(bytes.extract()?))
}

/// Converts text with surrogates, which any text can have on Windows.
#[cfg(not(unix))]
fn with_surrogates(text: &Bound<'_, PyString>) -> PyResult<OsString> {
    text.extract()
}
