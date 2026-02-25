use {
    crate::{EventPayload, private},
    std::{any::Any, sync::Arc},
};

// Mark DataType as a valid EventPayload implementor (sealed).
impl private::Sealed for DataType {}

/// Dynamically typed event payload.
///
/// `Complex` allows nesting multiple `DataType` values (e.g. tuples).
/// `Custom` wraps any `Send + Sync + 'static` value behind an `Arc` so that
/// the type erases cleanly and the value can be cheaply cloned / shared across
/// threads.
///
/// # Variant naming note
/// The string variant is named `Str` (not `String`) to avoid shadowing the
/// standard-library `String` type inside `match` arms and `From` impls.
#[non_exhaustive]
#[derive(Clone, Debug)]
pub enum DataType {
    None,
    Bool(bool),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    U32(u32),
    U64(u64),
    Usize(usize),
    F32(f32),
    F64(f64),
    /// A UTF-8 string payload.
    Str(String),
    /// Composite value (tuple, list, …).
    Complex(Vec<DataType>),
    /// Arbitrary user-defined type, accessible via [`EventPayload::as_any`].
    Custom(Arc<dyn Any + Send + Sync>),
}

impl DataType {
    /// Wrap any `Send + Sync + 'static` value as a [`DataType::Custom`].
    pub fn custom<T: Any + Send + Sync>(val: T) -> Self { DataType::Custom(Arc::new(val)) }

    /// Destructure a 2-element [`DataType::Complex`] payload.
    ///
    /// Returns `Some((&A, &B))` when the payload is `Complex` with exactly two
    /// elements whose types match `A` and `B`; `None` otherwise.
    ///
    /// # Example
    /// ```rust
    /// use egui_event::DataType;
    ///
    /// let pair: DataType = (1_i32, 2_i64).into();
    /// let (x, y) = pair.as_pair::<i32, i64>().unwrap();
    /// assert_eq!(*x, 1);
    /// assert_eq!(*y, 2);
    /// ```
    pub fn as_pair<A: 'static, B: 'static>(&self) -> Option<(&A, &B)> {
        if let DataType::Complex(vs) = self
            && vs.len() == 2
        {
            let a = vs[0].as_any().downcast_ref::<A>()?;
            let b = vs[1].as_any().downcast_ref::<B>()?;
            return Some((a, b));
        }
        None
    }

    /// Destructure a 3-element [`DataType::Complex`] payload.
    ///
    /// Returns `Some((&A, &B, &C))` when the payload is `Complex` with exactly
    /// three elements whose types match `A`, `B`, and `C`; `None` otherwise.
    ///
    /// # Example
    /// ```rust
    /// use egui_event::DataType;
    ///
    /// let triple: DataType = (1_i32, 2_i64, "hi").into();
    /// let (x, y, z) = triple.as_triple::<i32, i64, String>().unwrap();
    /// assert_eq!(*x, 1);
    /// assert_eq!(*y, 2);
    /// assert_eq!(z, "hi");
    /// ```
    pub fn as_triple<A: 'static, B: 'static, C: 'static>(&self) -> Option<(&A, &B, &C)> {
        if let DataType::Complex(vs) = self
            && vs.len() == 3
        {
            let a = vs[0].as_any().downcast_ref::<A>()?;
            let b = vs[1].as_any().downcast_ref::<B>()?;
            let c = vs[2].as_any().downcast_ref::<C>()?;
            return Some((a, b, c));
        }
        None
    }

    /// Destructure a 4-element [`DataType::Complex`] payload.
    ///
    /// Returns `Some((&A, &B, &C, &D))` when the payload is `Complex` with exactly
    /// four elements whose types match; `None` otherwise.
    pub fn as_quad<A: 'static, B: 'static, C: 'static, D: 'static>(
        &self,
    ) -> Option<(&A, &B, &C, &D)> {
        if let DataType::Complex(vs) = self
            && vs.len() == 4
        {
            let a = vs[0].as_any().downcast_ref::<A>()?;
            let b = vs[1].as_any().downcast_ref::<B>()?;
            let c = vs[2].as_any().downcast_ref::<C>()?;
            let d = vs[3].as_any().downcast_ref::<D>()?;
            return Some((a, b, c, d));
        }
        None
    }
}

#[allow(deprecated)]
impl EventPayload for DataType {
    /// Returns a reference to the inner value for downcasting.
    ///
    /// * `Custom`  — returns the inner `Arc` value directly (the user's type).
    /// * Primitive variants — returns a reference to the primitive.
    /// * `Complex` — returns a reference to the `Vec<DataType>`.
    /// * `None`    — returns `&()` so `try_extract!(data, ())` can be used to test for a no-data
    ///   payload without false-positive matches on `DataType` itself.
    /// * `Str(s)`  — returns `&String` (not `&str`).  Use `try_extract!(data, String)` to downcast;
    ///   `try_extract!(data, str)` will **not** work.
    fn as_any(&self) -> &dyn Any {
        match self {
            DataType::Custom(v) => v.as_ref(),
            DataType::Bool(v) => v,
            DataType::I8(v) => v,
            DataType::I16(v) => v,
            DataType::I32(v) => v,
            DataType::I64(v) => v,
            DataType::U32(v) => v,
            DataType::U64(v) => v,
            DataType::Usize(v) => v,
            DataType::F32(v) => v,
            DataType::F64(v) => v,
            DataType::Str(v) => v,
            DataType::Complex(v) => v,
            DataType::None => &(),
        }
    }

    fn is_none(&self) -> bool { matches!(self, DataType::None) }

    fn as_bool(&self) -> Option<bool> {
        if let DataType::Bool(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    fn as_i8(&self) -> Option<i8> {
        if let DataType::I8(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    fn as_i16(&self) -> Option<i16> {
        if let DataType::I16(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    fn as_i32(&self) -> Option<i32> {
        if let DataType::I32(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    fn as_i64(&self) -> Option<i64> {
        if let DataType::I64(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    fn as_u32(&self) -> Option<u32> {
        if let DataType::U32(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    fn as_u64(&self) -> Option<u64> {
        if let DataType::U64(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    fn as_usize(&self) -> Option<usize> {
        if let DataType::Usize(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    fn as_f32(&self) -> Option<f32> {
        if let DataType::F32(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    fn as_f64(&self) -> Option<f64> {
        if let DataType::F64(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    fn as_str(&self) -> Option<&str> {
        if let DataType::Str(v) = self {
            Some(v.as_str())
        } else {
            None
        }
    }

    // `as_string` is provided by the default impl in `EventPayload` (delegates to `as_str`).

    fn as_bool_at(&self, idx: usize) -> Option<bool> {
        if let DataType::Complex(vs) = self {
            vs.get(idx)?.as_bool()
        } else {
            None
        }
    }

    fn as_i8_at(&self, idx: usize) -> Option<i8> {
        if let DataType::Complex(vs) = self {
            vs.get(idx)?.as_i8()
        } else {
            None
        }
    }

    fn as_i16_at(&self, idx: usize) -> Option<i16> {
        if let DataType::Complex(vs) = self {
            vs.get(idx)?.as_i16()
        } else {
            None
        }
    }

    fn as_i32_at(&self, idx: usize) -> Option<i32> {
        if let DataType::Complex(vs) = self {
            vs.get(idx)?.as_i32()
        } else {
            None
        }
    }

    fn as_i64_at(&self, idx: usize) -> Option<i64> {
        if let DataType::Complex(vs) = self {
            vs.get(idx)?.as_i64()
        } else {
            None
        }
    }

    fn as_u32_at(&self, idx: usize) -> Option<u32> {
        if let DataType::Complex(vs) = self {
            vs.get(idx)?.as_u32()
        } else {
            None
        }
    }

    fn as_u64_at(&self, idx: usize) -> Option<u64> {
        if let DataType::Complex(vs) = self {
            vs.get(idx)?.as_u64()
        } else {
            None
        }
    }

    fn as_usize_at(&self, idx: usize) -> Option<usize> {
        if let DataType::Complex(vs) = self {
            vs.get(idx)?.as_usize()
        } else {
            None
        }
    }

    fn as_f32_at(&self, idx: usize) -> Option<f32> {
        if let DataType::Complex(vs) = self {
            vs.get(idx)?.as_f32()
        } else {
            None
        }
    }

    fn as_f64_at(&self, idx: usize) -> Option<f64> {
        if let DataType::Complex(vs) = self {
            vs.get(idx)?.as_f64()
        } else {
            None
        }
    }

    fn as_str_at(&self, idx: usize) -> Option<&str> {
        if let DataType::Complex(vs) = self {
            vs.get(idx)?.as_str()
        } else {
            None
        }
    }

    fn as_slice(&self) -> Option<&[DataType]> {
        if let DataType::Complex(vs) = self {
            Some(vs.as_slice())
        } else {
            None
        }
    }
}

// ── From impls ──────────────────────────────────────────────────────────────

impl From<bool> for DataType {
    fn from(v: bool) -> Self { DataType::Bool(v) }
}
impl From<i8> for DataType {
    fn from(v: i8) -> Self { DataType::I8(v) }
}
impl From<i16> for DataType {
    fn from(v: i16) -> Self { DataType::I16(v) }
}
impl From<i32> for DataType {
    fn from(v: i32) -> Self { DataType::I32(v) }
}
impl From<i64> for DataType {
    fn from(v: i64) -> Self { DataType::I64(v) }
}
impl From<u32> for DataType {
    fn from(v: u32) -> Self { DataType::U32(v) }
}
impl From<u64> for DataType {
    fn from(v: u64) -> Self { DataType::U64(v) }
}
impl From<usize> for DataType {
    fn from(v: usize) -> Self { DataType::Usize(v) }
}
impl From<f32> for DataType {
    fn from(v: f32) -> Self { DataType::F32(v) }
}
impl From<f64> for DataType {
    fn from(v: f64) -> Self { DataType::F64(v) }
}
impl From<String> for DataType {
    fn from(v: String) -> Self { DataType::Str(v) }
}
impl From<&str> for DataType {
    fn from(v: &str) -> Self { DataType::Str(v.to_string()) }
}
impl From<Vec<DataType>> for DataType {
    fn from(v: Vec<DataType>) -> Self { DataType::Complex(v) }
}

// Tuple From impls are provided up to 4-tuples.
// For larger tuples use: DataType::from(vec![a.into(), b.into(), ...])

impl<T1, T2> From<(T1, T2)> for DataType
where
    T1: Into<DataType>,
    T2: Into<DataType>,
{
    fn from((a, b): (T1, T2)) -> Self { DataType::Complex(vec![a.into(), b.into()]) }
}

impl<T1, T2, T3> From<(T1, T2, T3)> for DataType
where
    T1: Into<DataType>,
    T2: Into<DataType>,
    T3: Into<DataType>,
{
    fn from((a, b, c): (T1, T2, T3)) -> Self {
        DataType::Complex(vec![a.into(), b.into(), c.into()])
    }
}

impl<T1, T2, T3, T4> From<(T1, T2, T3, T4)> for DataType
where
    T1: Into<DataType>,
    T2: Into<DataType>,
    T3: Into<DataType>,
    T4: Into<DataType>,
{
    fn from((a, b, c, d): (T1, T2, T3, T4)) -> Self {
        DataType::Complex(vec![a.into(), b.into(), c.into(), d.into()])
    }
}
