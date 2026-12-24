// Ctrl+C on a photo: the host's small JPEG on the clipboard. The clipboard takes PNG only,
// so its pixels are drawn and encoded again. The item is made at once, inside the key press.

export function copyJpeg(jpeg: Promise<string>): Promise<void> {
  const png = jpeg.then(async (base64) => {
    const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
    const picture = await createImageBitmap(new Blob([bytes], { type: "image/jpeg" }));
    const canvas = new OffscreenCanvas(picture.width, picture.height);
    canvas.getContext("2d")!.drawImage(picture, 0, 0);
    picture.close();
    return canvas.convertToBlob({ type: "image/png" });
  });
  return navigator.clipboard.write([new ClipboardItem({ "image/png": png })]);
}
