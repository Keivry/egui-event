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
    I128(i128),

    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    U128(u128),
    Usize(usize),
    Isize(isize),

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
    pub fn custom<T: Any + Send + Sync + 'static>(val: T) -> Self {
        DataType::Custom(Arc::new(val))
    }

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
    #[must_use]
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
    #[must_use]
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
    #[must_use]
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

impl EventPayload for DataType {
    /// Returns a reference to the inner value for downcasting.
    ///
    /// * `Custom`  — returns a reference to the wrapped value (the user's type, not the `Arc`
    ///   itself).
    /// * Primitive variants — returns a reference to the primitive.
    /// * `Complex` — returns a reference to the `Vec<DataType>`.
    /// * `None`    — returns `&()` so `try_extract!(data, ())` tests for no-data payload.
    /// * `Str(s)`  — returns `&String`.  Use `try_extract!(data, str)` to get `&str` directly
    ///   (preferred), or `try_extract!(data, String)` if you need a `&String`.
    fn as_any(&self) -> &dyn Any {
        match self {
            DataType::Custom(v) => v.as_ref(),
            DataType::Bool(v) => v,
            DataType::I8(v) => v,
            DataType::I16(v) => v,
            DataType::I32(v) => v,
            DataType::I64(v) => v,
            DataType::I128(v) => v,
            DataType::U8(v) => v,
            DataType::U16(v) => v,
            DataType::U32(v) => v,
            DataType::U64(v) => v,
            DataType::U128(v) => v,
            DataType::Usize(v) => v,
            DataType::Isize(v) => v,
            DataType::F32(v) => v,
            DataType::F64(v) => v,
            DataType::Str(v) => v,
            DataType::Complex(v) => v,
            DataType::None => &(),
        }
    }

    fn is_none(&self) -> bool { matches!(self, DataType::None) }

    fn as_slice(&self) -> Option<&[DataType]> {
        if let DataType::Complex(vs) = self {
            Some(vs.as_slice())
        } else {
            None
        }
    }
}

// ── PartialEq ───────────────────────────────────────────────────────────────

/// Structural equality for all variants.
///
/// # Floating-point caveat
///
/// `F32` and `F64` comparisons use the built-in `==` operator, which means
/// `NaN != NaN` per IEEE 754.  If you need total-order comparison for
/// floating-point payloads, downcast via [`EventPayload::as_any`] and compare
/// with [`f32::total_cmp`] / [`f64::total_cmp`] yourself.
///
/// # `Custom` variant
///
/// `Custom` uses pointer identity ([`Arc::ptr_eq`]): two `Custom` values are
/// equal iff they wrap the same `Arc` allocation.  To compare custom payloads
/// by value, downcast them with [`EventPayload::as_any`] and compare the
/// concrete type.
impl PartialEq for DataType {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (DataType::None, DataType::None) => true,
            (DataType::Bool(a), DataType::Bool(b)) => a == b,
            (DataType::I8(a), DataType::I8(b)) => a == b,
            (DataType::I16(a), DataType::I16(b)) => a == b,
            (DataType::I32(a), DataType::I32(b)) => a == b,
            (DataType::I64(a), DataType::I64(b)) => a == b,
            (DataType::I128(a), DataType::I128(b)) => a == b,
            (DataType::U8(a), DataType::U8(b)) => a == b,
            (DataType::U16(a), DataType::U16(b)) => a == b,
            (DataType::U32(a), DataType::U32(b)) => a == b,
            (DataType::U64(a), DataType::U64(b)) => a == b,
            (DataType::U128(a), DataType::U128(b)) => a == b,
            (DataType::Usize(a), DataType::Usize(b)) => a == b,
            (DataType::Isize(a), DataType::Isize(b)) => a == b,
            (DataType::F32(a), DataType::F32(b)) => a == b,
            (DataType::F64(a), DataType::F64(b)) => a == b,
            (DataType::Str(a), DataType::Str(b)) => a == b,
            (DataType::Complex(a), DataType::Complex(b)) => a == b,
            // Custom: compare by pointer identity (Arc::ptr_eq).
            // Two Custom values wrapping the same Arc are considered equal;
            // two distinct Arcs are not, even if their contents happen to be
            // equivalent.  There is no safe way to compare the inner values
            // without knowing the concrete type.
            (DataType::Custom(a), DataType::Custom(b)) => Arc::ptr_eq(a, b),
            _ => false,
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
impl From<u8> for DataType {
    fn from(v: u8) -> Self { DataType::U8(v) }
}
impl From<u16> for DataType {
    fn from(v: u16) -> Self { DataType::U16(v) }
}
impl From<i32> for DataType {
    fn from(v: i32) -> Self { DataType::I32(v) }
}
impl From<i64> for DataType {
    fn from(v: i64) -> Self { DataType::I64(v) }
}
impl From<i128> for DataType {
    fn from(v: i128) -> Self { DataType::I128(v) }
}
impl From<u32> for DataType {
    fn from(v: u32) -> Self { DataType::U32(v) }
}
impl From<u64> for DataType {
    fn from(v: u64) -> Self { DataType::U64(v) }
}
impl From<u128> for DataType {
    fn from(v: u128) -> Self { DataType::U128(v) }
}
impl From<usize> for DataType {
    fn from(v: usize) -> Self { DataType::Usize(v) }
}
impl From<isize> for DataType {
    fn from(v: isize) -> Self { DataType::Isize(v) }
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
