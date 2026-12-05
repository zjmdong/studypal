use anyhow::{ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use windows::{
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Graphics::Imaging::BitmapEncoder,
    Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream},
};

pub fn render(bytes: &[u8]) -> Result<Vec<String>> {
    let _apartment = crate::sensors::Apartment::new()?;
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    let document = PdfDocument::LoadFromStreamAsync(&stream)?.join()?;
    let count = document.PageCount()?;
    ensure!(
        (1..=6).contains(&count),
        "每份 PDF 支持 1–6 页，请选取需要讨论的页面。"
    );
    let mut images = Vec::new();
    for index in 0..count {
        let page = document.GetPage(index)?;
        let size = page.Size()?;
        ensure!(size.Width > 0. && size.Height > 0., "PDF 页面尺寸无效");
        // WinRT reports 96 dpi logical pixels. PDF points use 72 dpi.
        let scale = (1400. / size.Width.max(size.Height)).min(1.5);
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth((size.Width * scale).round().max(1.) as u32)?;
        options.SetDestinationHeight((size.Height * scale).round().max(1.) as u32)?;
        options.SetBitmapEncoderId(BitmapEncoder::JpegEncoderId()?)?;
        let output = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&output, &options)?
            .join()?;
        page.Close()?;
        let length = u32::try_from(output.Size()?)?;
        let reader = DataReader::CreateDataReader(&output.GetInputStreamAt(0)?)?;
        ensure!(
            reader.LoadAsync(length)?.join()? == length,
            "PDF 页面读取不完整"
        );
        let mut data = vec![0; length as usize];
        reader.ReadBytes(&mut data)?;
        images.push(format!("data:image/jpeg;base64,{}", STANDARD.encode(data)));
    }
    Ok(images)
}
