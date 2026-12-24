/**
 * Live preview on the graphics chip (WebGL2), like Lightroom and Capture One.
 *
 * The photo (with lens corrections, spot removal and retouch already done) is uploaded once.
 * Each slider move then sends only the colour grade as a small 3D table (33×33×33), and the
 * graphics chip looks every pixel up in it, which takes a millisecond or two even on a laptop.
 * The exact full render from the app still follows when the slider stops.
 */
const VS = `#version 300 es
in vec2 p;
out vec2 uv;
void main() { uv = vec2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5); gl_Position = vec4(p, 0.0, 1.0); }`;

const FS = `#version 300 es
precision highp float;
precision highp sampler3D;
uniform sampler2D photo;
uniform sampler3D lut;
in vec2 uv;
out vec4 color;
void main() {
  vec3 c = texture(photo, uv).rgb;
  // centre of the table's cells, so 0 and 1 hit the first and last entries exactly
  vec3 t = c * (32.0 / 33.0) + 0.5 / 33.0;
  color = vec4(texture(lut, t).rgb, 1.0);
}`;

export class GpuGrade {
  private gl: WebGL2RenderingContext;
  private canvas: HTMLCanvasElement;
  private photoTex: WebGLTexture;
  private lutTex: WebGLTexture;
  private lastUrl: string | null = null;
  baseKey: string | null = null;
  private hasLut = false;

  private constructor(canvas: HTMLCanvasElement, gl: WebGL2RenderingContext) {
    this.canvas = canvas;
    this.gl = gl;
    const sh = (type: number, src: string) => {
      const s = gl.createShader(type)!;
      gl.shaderSource(s, src);
      gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s) ?? "shader");
      return s;
    };
    const prog = gl.createProgram()!;
    gl.attachShader(prog, sh(gl.VERTEX_SHADER, VS));
    gl.attachShader(prog, sh(gl.FRAGMENT_SHADER, FS));
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(prog) ?? "link");
    gl.useProgram(prog);
    const buf = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(prog, "p");
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
    this.photoTex = gl.createTexture()!;
    this.lutTex = gl.createTexture()!;
    gl.uniform1i(gl.getUniformLocation(prog, "photo"), 0);
    gl.uniform1i(gl.getUniformLocation(prog, "lut"), 1);
  }

  /** null when this computer has no usable graphics chip (the app then works as before). */
  static create(): GpuGrade | null {
    try {
      const c = document.createElement("canvas");
      const gl = c.getContext("webgl2", { preserveDrawingBuffer: true, antialias: false });
      if (!gl) return null;
      return new GpuGrade(c, gl);
    } catch {
      return null;
    }
  }

  get ready() {
    return this.baseKey !== null && this.hasLut;
  }

  /** Upload the ungraded photo. */
  async setBase(url: string, key: string) {
    const img = new Image();
    img.src = url;
    await img.decode();
    const gl = this.gl;
    this.canvas.width = img.naturalWidth;
    this.canvas.height = img.naturalHeight;
    gl.viewport(0, 0, img.naturalWidth, img.naturalHeight);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.photoTex);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB8, gl.RGB, gl.UNSIGNED_BYTE, img);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    this.baseKey = key;
  }

  /** The grade as a 33³ RGB table (base64, red fastest). */
  setLut(b64: string) {
    const bin = atob(b64);
    const data = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) data[i] = bin.charCodeAt(i);
    const gl = this.gl;
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_3D, this.lutTex);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
    gl.texImage3D(gl.TEXTURE_3D, 0, gl.RGB8, 33, 33, 33, 0, gl.RGB, gl.UNSIGNED_BYTE, data);
    gl.texParameteri(gl.TEXTURE_3D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_3D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    for (const w of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T, gl.TEXTURE_WRAP_R]) gl.texParameteri(gl.TEXTURE_3D, w, gl.CLAMP_TO_EDGE);
    this.hasLut = true;
  }

  /** Draw and hand back a picture URL the viewer can show. */
  render(): Promise<string> {
    const gl = this.gl;
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    return new Promise((resolve, reject) =>
      this.canvas.toBlob(
        (b) => {
          if (!b) return reject(new Error("no picture"));
          const url = URL.createObjectURL(b);
          // free the previous picture's memory once the viewer has moved on to this one
          const old = this.lastUrl;
          this.lastUrl = url;
          if (old) setTimeout(() => URL.revokeObjectURL(old), 2000);
          resolve(url);
        },
        "image/jpeg",
        0.9,
      ),
    );
  }

  forget() {
    this.baseKey = null;
    this.hasLut = false;
  }
}
