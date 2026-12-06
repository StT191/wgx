
use std::{sync::mpsc::sync_channel, ops::RangeBounds};
use wgpu::{Buffer, BufferSlice, BufferSize, BufferViewMut, WriteOnly, util::StagingBelt, CommandEncoder};
use crate::{*};
use anyhow::{Result as Res};


pub trait WriteOnlyExtension {
  fn write_bytes<T: ReadBytes>(&mut self, byte_offset: u64, data: T);
  fn write_item<T: AsBytes>(&mut self, item_offset: usize, item: T);
  fn advance<T: ReadBytes>(&mut self, data: T);
  fn write_item_iter<T: AsBytes, I: Iterator<Item=T>>(&mut self, items: I) -> Result<usize, usize>;
}

impl WriteOnlyExtension for WriteOnly<'_, [u8]> {

  fn write_bytes<T: ReadBytes>(&mut self, byte_offset: u64, data: T) {
    let bytes = data.read_bytes();
    if byte_offset == 0 && self.len() == bytes.len() {
      self.copy_from_slice(bytes);
    } else {
      let start = byte_offset as usize;
      self.slice(start..(start + bytes.len())).copy_from_slice(bytes);
    }
  }

  fn write_item<T: AsBytes>(&mut self, item_offset: usize, item: T) {
    self.write_bytes(item_offset as u64 * size_of::<T>() as u64, &item)
  }

  fn advance<T: ReadBytes>(&mut self, data: T) {
    let bytes = data.read_bytes();
    self.write_bytes(0, bytes);
    self.split_off(..bytes.len());
  }

  fn write_item_iter<T: AsBytes, I: Iterator<Item=T>>(&mut self, data: I) -> Result<usize, usize> {
    unsafe {
      // SAFETY: self is valid for writes of u8
      let start = self.as_raw_element_ptr().as_ptr();
      let end = start.add(self.len());
      T::ptr_write_iter(start..end, data)
    }
  }

}


pub trait StagingBeltExtension {

  fn stage_bytes(
    &mut self, encoder: &mut CommandEncoder, target: &Buffer, byte_range: impl RangeBounds<u64>,
  ) -> BufferViewMut;

  fn stage<T: AsBytes>(
    &mut self, encoder: &mut CommandEncoder, target: &Buffer, item_range: impl RangeBounds<usize>,
  ) -> BufferViewMut;

  fn write_bytes<T: ReadBytes>(
    &mut self, encoder: &mut CommandEncoder, target: &Buffer, byte_offset: u64, data: T,
  );

  fn write_item<T: AsBytes>(
    &mut self, encoder: &mut CommandEncoder, target: &Buffer, item_offset: usize, item: T,
  );

  fn write_bytes_iter<T: AsBytes, I: Iterator<Item=T>>(
    &mut self, encoder: &mut CommandEncoder, target: &Buffer, byte_offset: u64, data: I,
  ) -> Result<usize, usize>;

  fn write_item_iter<T: AsBytes, I: Iterator<Item=T>>(
    &mut self, encoder: &mut CommandEncoder, target: &Buffer, item_offset: usize, data: I,
  ) -> Result<usize, usize>;

}

impl StagingBeltExtension for StagingBelt {

  fn stage_bytes(
    &mut self, encoder: &mut CommandEncoder, target: &Buffer, byte_range: impl RangeBounds<u64>,
  ) -> BufferViewMut {
    let byte_range = byte_range.map_into(0..target.size()).expect("byte-range can not exceed the target size");
    let byte_size = BufferSize::new(byte_range.end-byte_range.start).expect("write-buffer size can not be zero");
    self.write_buffer(encoder, target, byte_range.start, byte_size)
  }

  fn stage<T: AsBytes>(
    &mut self, encoder: &mut CommandEncoder, target: &Buffer, item_range: impl RangeBounds<usize>,
  ) -> BufferViewMut {
    self.stage_bytes(encoder, target, item_range.map_bounds(|i| *i as u64 * size_of::<T>() as u64))
  }

  fn write_bytes<T: ReadBytes>(
    &mut self, encoder: &mut CommandEncoder, target: &Buffer, byte_offset: u64, data: T,
  ) {
    let bytes = data.read_bytes();
    self.stage_bytes(encoder, target, byte_offset..(byte_offset + bytes.len() as u64)).copy_from_slice(bytes);
  }

  fn write_item<T: AsBytes>(&mut self, encoder: &mut CommandEncoder, target: &Buffer, item_offset: usize, item: T,
  ) {
    self.write_bytes(encoder, target, item_offset as u64 * size_of::<T>() as u64, &item)
  }

  fn write_bytes_iter<T: AsBytes, I: Iterator<Item=T>>(
    &mut self, encoder: &mut CommandEncoder, target: &Buffer, byte_offset: u64, data: I,
  ) -> Result<usize, usize> {
    let hint = data.size_hint();
    let byte_size = hint.1.unwrap_or(hint.0) as u64 * size_of::<T>() as u64;
    let mut staging = self.stage_bytes(encoder, target, byte_offset..(byte_offset + byte_size));
    staging.slice(..).write_item_iter(data)
  }

  fn write_item_iter<T: AsBytes, I: Iterator<Item=T>>(
    &mut self, encoder: &mut CommandEncoder, target: &Buffer, item_offset: usize, items: I,
  ) -> Result<usize, usize> {
    self.write_bytes_iter(encoder, target, item_offset as u64 * size_of::<T>() as u64, items)
  }

}


#[derive(Debug)]
pub struct StagingEncoder {
  pub device: wgpu::Device,
  pub queue: wgpu::Queue,
  pub encoder: CommandEncoder,
  pub staging_belt: StagingBelt,
}

impl StagingEncoder {

  pub fn new(gx: &impl WgxDeviceQueue, chunk_size: u64) -> Self {
    Self {
      device: gx.device().clone(),
      queue: gx.queue().clone(),
      encoder: gx.command_encoder(),
      staging_belt: StagingBelt::new(gx.device().clone(), chunk_size),
    }
  }

  pub fn submit(&mut self) {
    self.staging_belt.finish();
    let encoder = std::mem::replace(&mut self.encoder, self.device.command_encoder());
    self.queue.submit([encoder.finish()]);
    self.staging_belt.recall();
  }

  pub fn stage_bytes(&mut self, target: &Buffer, byte_range: impl RangeBounds<u64>) -> BufferViewMut {
    self.staging_belt.stage_bytes(&mut self.encoder, target, byte_range)
  }

  pub fn stage<T: AsBytes>(&mut self, target: &Buffer, item_range: impl RangeBounds<usize>) -> BufferViewMut {
    self.staging_belt.stage::<T>(&mut self.encoder, target, item_range)
  }

  pub fn write_bytes<T: ReadBytes>(&mut self, target: &Buffer, byte_offset: u64, data: T) {
    self.staging_belt.write_bytes(&mut self.encoder, target, byte_offset, data)
  }

  pub fn write_item<T: AsBytes>(&mut self, target: &Buffer, item_offset: usize, data: T) {
    self.staging_belt.write_item(&mut self.encoder, target, item_offset, data)
  }

  pub fn write_bytes_iter<T: AsBytes, I>(&mut self, target: &Buffer, byte_offset: u64, data: I) -> Result<usize, usize>
    where I: Iterator<Item=T>
  {
    self.staging_belt.write_bytes_iter(&mut self.encoder, target, byte_offset, data)
  }

  pub fn write_item_iter<T: AsBytes, I>(&mut self, target: &Buffer, item_offset: usize, data: I) -> Result<usize, usize>
    where I: Iterator<Item=T>
  {
    self.staging_belt.write_item_iter(&mut self.encoder, target, item_offset, data)
  }
}


pub trait WithMapSync {
  fn with_map_sync<T>(&self, gx: &impl WgxDevice, mode: MapMode, cb: impl FnOnce(&BufferSlice) -> T) -> Res<T>;
}

impl WithMapSync for BufferSlice<'_> {

  fn with_map_sync<T>(&self, gx: &impl WgxDevice, mode: MapMode, cb: impl FnOnce(&BufferSlice) -> T) -> Res<T> {
    let res = {
      let (sender, receiver) = sync_channel(1);

      self.map_async(mode, move |result| {
        let _ = sender.send(result);
      });

      gx.device().poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
      })?; // poll blocking

      receiver.recv()??;

      cb(self)
    };

    self.buffer().unmap();

    Ok(res)
  }
}