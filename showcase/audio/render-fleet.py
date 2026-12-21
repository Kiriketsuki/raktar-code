"""Render the browser score to an MP3 with Playwright Chromium and FFmpeg."""
import argparse
import base64
from pathlib import Path
import subprocess
from playwright.sync_api import sync_playwright

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("output", type=Path)
parser.add_argument("--chromium", help="Path to an installed Chromium executable")
args = parser.parse_args()
page_file = Path(__file__).resolve().with_name("fleet.html")
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(executable_path=args.chromium)
    page = browser.new_page()
    page.goto(page_file.as_uri())
    frames = page.evaluate("""async () => {
      window.masterBuffer = await Fleet.render();
      return masterBuffer.length;
    }""")
    with subprocess.Popen([
        "ffmpeg", "-v", "error", "-n", "-f", "f32le", "-ar", "32000", "-ac", "2",
        "-i", "pipe:0", "-map_metadata", "-1", "-codec:a", "libmp3lame", "-q:a", "2",
        str(args.output),
    ], stdin=subprocess.PIPE) as encoder:
        for start in range(0, frames, 65536):
            block = page.evaluate("""start => {
              const end = Math.min(masterBuffer.length,start+65536);
              const pcm = new Float32Array((end-start)*2);
              for (let ch=0; ch<2; ch++) {
                const source=masterBuffer.getChannelData(ch);
                for(let i=start;i<end;i++) pcm[(i-start)*2+ch]=source[i];
              }
              const bytes=new Uint8Array(pcm.buffer);
              let text='';
              for(let i=0;i<bytes.length;i+=8192)
                text+=String.fromCharCode(...bytes.subarray(i,i+8192));
              return btoa(text);
            }""", start)
            encoder.stdin.write(base64.b64decode(block))
        encoder.stdin.close()
        if encoder.wait():
            raise RuntimeError("FFmpeg could not encode the stereo master")
    browser.close()
