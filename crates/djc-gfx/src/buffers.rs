use wgpu::*;

/// A buffer that is rewritten every frame and grows when the data outgrows it.
pub struct Growable {
    pub buffer: Buffer,
    label: &'static str,
    usage: BufferUsages,
}

impl Growable {
    pub fn new(device: &Device, label: &'static str, usage: BufferUsages) -> Self {
        let usage = usage | BufferUsages::COPY_DST;
        Self { buffer: Self::allocate(device, label, usage, 1 << 16), label, usage }
    }

    fn allocate(device: &Device, label: &str, usage: BufferUsages, size: u64) -> Buffer {
        device.create_buffer(&BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
    }

    /// Returns whether the buffer was replaced, which invalidates bind groups using it.
    pub fn write<T: bytemuck::Pod>(&mut self, device: &Device, queue: &Queue, data: &[T]) -> bool {
        let bytes: &[u8] = bytemuck::cast_slice(data);
        let grow = bytes.len() as u64 > self.buffer.size();
        if grow {
            self.buffer = Self::allocate(device, self.label, self.usage, (bytes.len() as u64).next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, bytes);
        grow
    }
}
