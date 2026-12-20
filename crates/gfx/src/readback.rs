use crate::error::GfxError;
use crate::gpu::Gpu;
use crate::renderer::FrameInfo;

const ROW_ALIGNMENT: u32 = 256;

/// Copies a BGRA render target to CPU memory as RGBA rows.
pub(crate) fn read_texture(gpu: &Gpu, texture: &wgpu::Texture, info: FrameInfo) -> Result<Vec<u8>, GfxError> {
    let padded_row = (info.width * 4).div_ceil(ROW_ALIGNMENT) * ROW_ALIGNMENT;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("aide readback"),
        size: (padded_row * info.height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("aide readback") });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded_row), rows_per_image: Some(info.height) },
        },
        wgpu::Extent3d { width: info.width, height: info.height, depth_or_array_layers: 1 },
    );
    gpu.queue.submit(Some(encoder.finish()));
    map_and_wait(gpu, &buffer)?;
    let mapped = buffer.slice(..).get_mapped_range().map_err(|error| GfxError::Readback(error.to_string()))?;
    Ok(unpad_bgra(&mapped, padded_row as usize, info))
}

fn map_and_wait(gpu: &Gpu, buffer: &wgpu::Buffer) -> Result<(), GfxError> {
    let (sender, receiver) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|error| GfxError::Readback(error.to_string()))?;

    match receiver.recv() {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(GfxError::Readback(error.to_string())),
        Err(error) => Err(GfxError::Readback(error.to_string())),
    }
}

fn unpad_bgra(mapped: &[u8], padded_row: usize, info: FrameInfo) -> Vec<u8> {
    let row_bytes = info.width as usize * 4;
    let mut pixels = Vec::with_capacity(row_bytes * info.height as usize);

    for row in mapped.chunks(padded_row).take(info.height as usize) {
        for pixel in row[..row_bytes].as_chunks::<4>().0 {
            pixels.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
        }
    }

    pixels
}

/// Encodes tightly packed RGBA pixels as a PNG file.
pub fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, GfxError> {
    let mut output = Vec::new();
    let mut encoder = png::Encoder::new(&mut output, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|error| GfxError::Readback(error.to_string()))?;
    writer.write_image_data(rgba).map_err(|error| GfxError::Readback(error.to_string()))?;
    writer.finish().map_err(|error| GfxError::Readback(error.to_string()))?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpads_rows_and_swaps_channels() {
        let info = FrameInfo { width: 1, height: 2, scale: 1.0 };
        let mapped = [1, 2, 3, 9, 0, 0, 0, 0, 4, 5, 6, 9, 0, 0, 0, 0];
        assert_eq!(unpad_bgra(&mapped, 8, info), vec![3, 2, 1, 255, 6, 5, 4, 255]);
    }

    #[test]
    fn encodes_valid_png() {
        let png = encode_png(&[255, 0, 0, 255], 1, 1).unwrap();
        assert_eq!(&png[1..4], b"PNG");
    }
}
