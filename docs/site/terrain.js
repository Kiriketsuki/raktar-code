/* A regular triangular grid carries a history-derived relief field.
   Summit amplitudes are uniforms so manifest edits deform the same mesh. */
const vertex = `#version 300 es
in vec2 site;
uniform vec3 peaks[15];
uniform vec4 camera;
out vec3 world;
out float focus;
uniform int selected;
void main(){
  float z=0.0;
  focus=0.0;
  for(int i=0;i<15;i++){
    vec2 d=site-peaks[i].xy;
    float g=exp(-dot(d,d)*1.9);
    z+=g*peaks[i].z;
    if(i==selected) focus=g;
  }
  z*=1.0+.09*sin(site.x*7.0+site.y*3.0)+.075*sin(site.y*8.0-site.x*4.0)+.045*sin(site.x*13.0+site.y*9.0);
  world=vec3(site,z);
  float x=dot(site,vec2(cos(camera.x),-sin(camera.x)));
  float depth=dot(site,vec2(sin(camera.x),cos(camera.x)));
  float y=z*.88-depth*camera.y-.52;
  gl_Position=vec4(x*camera.z,y*camera.w,(-depth-z*.42)*.09,1.0);
}`
const fragment = `#version 300 es
precision highp float;
in vec3 world;
in float focus;
uniform float phase;
out vec4 color;
float line(float x){
  return 1.0-smoothstep(.0,max(fwidth(x)*1.15,.025),abs(fract(x+.5)-.5));
}
void main(){
  float z=world.z;
  vec3 normal=normalize(cross(dFdx(world),dFdy(world)));
  float light=abs(dot(normal,normalize(vec3(-.55,-.43,.84))));
  float grid=max(line(world.x*2.),line(world.y*2.));
  float land=smoothstep(.055,.16,z);
  vec3 sea=mix(vec3(.069,.112,.083),vec3(.17,.235,.175),grid*.58);
  vec3 vegetation=mix(vec3(.092,.17,.125),vec3(.32,.43,.295),light*.76+z*.12);
  vec3 ink=mix(vec3(.56,.68,.46),vec3(1.,.61,.32),smoothstep(.28,.95,z)+focus*.12);
  float contour=line(z*22.0);
  float major=line(z*5.5);
  vec3 base=mix(sea,vegetation,land);
  base=mix(base,ink,land*(contour*.65+major*.28));
  float sweep=exp(-pow((fract(z*.6-phase*.17)-.5)*24.,2.));
  base+=vec3(.30,.14,.045)*focus*sweep*land;
  color=vec4(base,1.);
}`
export function terrain(canvas) {
  const gl = canvas.getContext('webgl2', { alpha: true, antialias: true })
  if (!gl) return null
  const program = gl.createProgram()
  for (const [kind, source] of [
    [gl.VERTEX_SHADER, vertex],
    [gl.FRAGMENT_SHADER, fragment],
  ]) {
    const shader = gl.createShader(kind)
    gl.shaderSource(shader, source)
    gl.compileShader(shader)
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS))
      throw Error(gl.getShaderInfoLog(shader))
    gl.attachShader(program, shader)
  }
  gl.linkProgram(program)
  if (!gl.getProgramParameter(program, gl.LINK_STATUS))
    throw Error(gl.getProgramInfoLog(program))
  gl.useProgram(program)
  const cols = 244,
    rows = 140,
    vertices = [],
    indices = []
  for (let j = 0; j <= rows; j++)
    for (let i = 0; i <= cols; i++) {
      vertices.push((i / cols - 0.5) * 10.9, (j / rows - 0.5) * 6.3)
      const a = j * (cols + 1) + i
      if (i < cols && j < rows)
        indices.push(a, a + 1, a + cols + 1, a + 1, a + cols + 2, a + cols + 1)
    }
  function upload(type, array) {
    gl.bindBuffer(type, gl.createBuffer())
    gl.bufferData(type, array, gl.STATIC_DRAW)
  }
  upload(gl.ARRAY_BUFFER, new Float32Array(vertices))
  const loc = gl.getAttribLocation(program, 'site')
  gl.enableVertexAttribArray(loc)
  gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0)
  upload(gl.ELEMENT_ARRAY_BUFFER, new Uint16Array(indices))
  const uniform = Object.fromEntries(
    ['peaks[0]', 'camera', 'phase', 'selected'].map((key) => [
      key,
      gl.getUniformLocation(program, key),
    ]),
  )
  gl.enable(gl.DEPTH_TEST)
  return (peaks, camera, time, selected) => {
    const d = Math.min(devicePixelRatio, 1.6)
    const w = Math.round(canvas.clientWidth * d),
      h = Math.round(canvas.clientHeight * d)
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w
      canvas.height = h
    }
    gl.viewport(0, 0, w, h)
    gl.clearColor(0, 0, 0, 0)
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT)
    gl.uniform3fv(uniform['peaks[0]'], peaks.flat())
    gl.uniform4fv(uniform.camera, camera)
    gl.uniform1f(uniform.phase, time)
    gl.uniform1i(uniform.selected, selected)
    gl.drawElements(gl.TRIANGLES, indices.length, gl.UNSIGNED_SHORT, 0)
  }
}
