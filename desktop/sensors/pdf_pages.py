"""Rasterize a short worksheet PDF, including handwriting and scans, for a visual turn."""
import base64
import io
from contextlib import closing
import json
import sys

import pypdfium2 as pdfium


def pages(data):
    with closing(pdfium.PdfDocument(data)) as document:
        if not 1 <= len(document) <= 6:
            raise ValueError("每份 PDF 支持 1–6 页，请选取需要讨论的页面。")
        result = []
        for page in document:
            width, height = page.get_size()
            if min(width, height) <= 0:
                raise ValueError("PDF 页面尺寸无效。")
            bitmap = page.render(scale=min(2., 1400 / max(width, height)))
            out = io.BytesIO()
            bitmap.to_pil().convert("RGB").save(out, "JPEG", quality=83)
            result.append("data:image/jpeg;base64," + base64.b64encode(out.getvalue()).decode())
            bitmap.close()
            page.close()
        return result

if __name__ == "__main__":
    try:
        print(json.dumps({"pages": pages(sys.stdin.buffer.read())}))
    except ValueError as exc:
        print(json.dumps({"error": str(exc)}))
    except Exception:
        print(json.dumps({"error": "无法读取 PDF，请检查文件是否损坏或已加密。"}))
