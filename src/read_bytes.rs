
use std::ops::{Range, RangeBounds, Bound};
use crate::buffer_helper::MapRangeBounds;
use core::slice;
use bytemuck::Pod;


#[inline]
pub const fn byte_size<T: AsBytes>(item_count: usize) -> usize { item_count * size_of::<T>() }

#[inline]
pub const fn item_count<T: AsBytes>(byte_size: usize) -> usize { byte_size / size_of::<T>() }

#[inline]
pub const fn byte_rem<T: AsBytes>(byte_size: usize) -> usize { byte_size % size_of::<T>() }


/// # Safety
/// Safety is guaranteed by the NoUninit binding of Pod.
pub unsafe trait AsBytes: Pod {

    #[inline]
    fn as_bytes(&self) -> &[u8] {
        // SAFETY: is guranteed by the NoUninit binding
        unsafe { slice::from_raw_parts(self as *const Self as *const u8, size_of::<Self>()) }
    }

    #[inline]
    fn byte_size(item_count: usize) -> usize { byte_size::<Self>(item_count) }

    #[inline]
    fn item_count(byte_size: usize) -> usize { item_count::<Self>(byte_size) }

    #[inline]
    fn byte_rem(byte_size: usize) -> usize { byte_rem::<Self>(byte_size) }

    #[inline]
    fn byte_range(item_range: impl RangeBounds<usize>) -> (Bound<usize>, Bound<usize>) {
        item_range.map_bounds(|i| i * size_of::<Self>())
    }

    #[inline]
    fn write_item(dest: &mut[u8], item_offset: usize, item: Self) {
        dest[Self::byte_range(item_offset..(item_offset+1))].copy_from_slice(item.as_bytes())
    }

    /// SAFETY: `dest` needs to be valid for writes of u8
    unsafe fn ptr_write_iter(dest: Range<*mut u8>, data: impl Iterator<Item=Self>) -> Result<usize, usize> {

        let Range { start: mut ptr, end } = dest;
        let mut count = 0;

        // SAFETY: Check that we don't write past end!
        unsafe {
            for chunk in data {

                let stop = ptr.add(size_of::<Self>());

                if stop > end {
                    return Err(count);
                }

                ptr.copy_from_nonoverlapping(
                    &chunk as *const Self as *const u8,
                    size_of::<Self>(),
                );

                count += 1;
                ptr = stop;
            }
        }

        Ok(count)
    }

    #[inline]
    fn write_iter(dest: &mut[u8], data: impl Iterator<Item=Self>) -> Result<usize, usize> {
        // SAFETY: `&mut[u8]` is always valid for writes of u8
        unsafe { Self::ptr_write_iter(dest.as_mut_ptr_range(), data) }
    }
}


// we use pod here to cover all arrays as well
unsafe impl<T: Pod> AsBytes for T {}


pub trait ReadBytes {

    fn read_bytes(&self) -> &[u8];

    #[inline]
    fn copy_bytes_to(&self, dest: &mut[u8]) { dest.copy_from_slice(self.read_bytes()) }
}

impl<T: AsBytes> ReadBytes for &T {

    #[inline]
    fn read_bytes(&self) -> &[u8] { (*self).as_bytes() }
}

impl<T: AsBytes> ReadBytes for &[T] {

    #[inline]
    fn read_bytes(&self) -> &[u8] {
        // SAFETY: guaranteed by AsBytes binding
        unsafe { slice::from_raw_parts(self.as_ptr() as *const u8, size_of_val(*self)) }
    }
}