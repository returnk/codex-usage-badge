/* Stored wave heights drive material displacement and surface-normal reflections.
 * No desktop capture. The static theme remains available when WebGL cannot run.
 */
(() => {
  const vertex = `attribute vec2 a_position; varying vec2 v_uv;
    void main(){v_uv=a_position*.5+.5;gl_Position=vec4(a_position,0.,1.);}`;
  const fragment = `precision highp float;
    varying vec2 v_uv;
    uniform vec2 u_size, u_paintSize, u_mouse, u_sceneSize, u_origin;
    uniform float u_radius, u_bevel, u_energy, u_kind, u_textured, u_border, u_opacity;
    uniform sampler2D u_material, u_wave;
    uniform vec2 u_sourceSlice;
    uniform vec3 u_tint;

    float slice(float x,float extent,float border,float source){
      border=min(border,extent*.5);
      if(x<border)return x/border*source;
      if(x>extent-border)return 1.-(extent-x)/border*source;
      return source+(x-border)/max(extent-2.*border,.01)*(1.-2.*source);
    }

    float shape(vec2 p){
      // The host frame already reserves the circle's transparent safety inset.
      bool circle=u_kind>.5&&u_kind<1.5&&abs(u_size.x-u_size.y)<.5;
      if(circle)return length(p)-(u_size.x*.5-.15);
      vec2 q=abs(p)-u_size*.5+vec2((u_kind>1.5?.15:1.)+u_radius);
      return length(max(q,0.))+min(max(q.x,q.y),0.)-u_radius;
    }
    void main(){
      vec2 p=(v_uv-.5)*u_paintSize;
      vec2 waveUV=(p+u_origin)/u_sceneSize;
      if(u_kind>1.5)waveUV.y=u_origin.y/u_sceneSize.y;
      vec4 water=texture2D(u_wave,clamp(waveUV,0.,1.));
      vec2 waterSlope=(water.rg-vec2(128./255.))*2.;
      vec2 localUV=p/u_size+.5;
      float sd=shape(p);
      float coverage=1.-smoothstep(-.65,.65,sd);
      if(coverage<.002) discard;
      vec2 edge=vec2(shape(p+vec2(.35,0.))-shape(p-vec2(.35,0.)),
                     shape(p+vec2(0.,.35))-shape(p-vec2(0.,.35)))/.7;
      float t=clamp(1.+sd/u_bevel,0.,.998);
      float slope=t/sqrt(max(.004,1.-t*t));
      vec2 normalXY=edge*slope*.85;

      // Keep the tube shell and quota endpoint fixed; only its inner light moves.
      normalXY+=waterSlope*(u_kind>2.5?.7:u_kind>1.5?0.:2.8);
      vec3 n=normalize(vec3(normalXY,1.));
      vec3 view=vec3(0.,0.,1.);
      float fresnel=.04+.96*pow(1.-n.z,5.);
      vec2 mouse=clamp(u_mouse/u_size,-.5,.5);
      vec3 light=normalize(vec3(-.32+mouse.x*.18,.65+mouse.y*.15,.8));
      float specular=pow(max(dot(n,normalize(view+light)),0.),85.);

      vec3 color=u_tint;
      float alpha=.96;
      if(u_textured>.5){
        vec2 sourceUV=v_uv;
        if(u_border>0.)sourceUV=vec2(slice(v_uv.x*u_size.x,u_size.x,u_border,u_sourceSlice.x),slice(v_uv.y*u_size.y,u_size.y,u_border,u_sourceSlice.y));
        // Warp the material's reflection, never the DOM text or the desktop.
        vec2 warp=waterSlope*.055;
        vec4 material=texture2D(u_material,clamp(sourceUV+warp,.001,.999));
        float dispersion=.0007*pow(t,3.)+length(waterSlope)*.001;
        material.r=texture2D(u_material,clamp(sourceUV+warp+edge*dispersion,.001,.999)).r;
        material.b=texture2D(u_material,clamp(sourceUV+warp-edge*dispersion,.001,.999)).b;
        float lightShift=max(0.,specular-.12)*min(1.,length(waterSlope)*15.)*(.7+.3*fresnel);
        float convergence=max(0.,water.b-128./255.)*2.;
        // Filter transparent rims in premultiplied space, then light straight RGB.
        color=mix(material.rgb/max(material.a,.001),vec3(1.),clamp(lightShift*.50+convergence*.30,0.,.65));
        color*=1.-min(.16,max(0.,128./255.-water.b)*.65);
        alpha=material.a;
      } else if(u_kind>1.5){
        float liquidY=localUV.y;
        if(u_kind>2.5)liquidY-=clamp(waterSlope.y*.12,-.025,.025);
        float cylinder=sqrt(max(0.,1.-pow(liquidY*2.-1.,2.)));
        float upper=exp(-pow((liquidY-.80)/.085,2.));
        float lower=exp(-pow((liquidY-.13)/.13,2.));
        if(u_kind<2.5){
          color=mix(vec3(.45,.62,.69),vec3(.96,1.,1.),cylinder*.65);
          color=mix(color,vec3(1.),max(upper,lower)*.8);
          alpha=.58;
        }else{
          vec3 liquid=u_tint;
          color=liquid*(.65+.35*cylinder);
          color=mix(color,vec3(.95,1.,1.),upper*.46+lower*.19);
          float meniscus=exp(-pow((1.-localUV.x)*u_size.x/max(u_size.y*.65,1.),2.));
          color=mix(color,vec3(.98,1.,1.),meniscus*(.10+.20*cylinder));
          color=mix(color,vec3(1.),specular*.10*u_energy);
          alpha=.9;
        }
      }
      // Quota sections suppress background text in their centers, retaining soft rims.
      float opacity=u_kind<.5&&u_opacity<1.?mix(u_opacity,1.,1.-smoothstep(-12.,-3.,sd)):u_opacity;
      alpha*=coverage*opacity;
      gl_FragColor=vec4(clamp(color,0.,1.)*alpha,alpha);
    }`;

  let started=false;
  async function start() {
    if (started || document.documentElement.dataset.theme!=='liquid' || !document.querySelector('.capsule,.detail-card')) return;
    started=true;
    themeObserver.disconnect();
    const canvas = document.createElement('canvas');
    canvas.className = 'live-material-canvas';
    canvas.setAttribute('aria-hidden', 'true');
    const gl = canvas.getContext('webgl', { alpha: true, premultipliedAlpha: true, antialias: false, depth: false, powerPreference: 'low-power' });
    if (!gl) { window.LiquidMaterialStudy = { error: 'WebGL unavailable; selected material retained' }; return; }
    let program;
    try {
      const compile = (type, source) => {
        const shader = gl.createShader(type);
        gl.shaderSource(shader, source); gl.compileShader(shader);
        if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(shader));
        return shader;
      };
      program = gl.createProgram();
      const shaders = [compile(gl.VERTEX_SHADER, vertex), compile(gl.FRAGMENT_SHADER, fragment)];
      for (const shader of shaders) gl.attachShader(program, shader);
      gl.linkProgram(program);
      for (const shader of shaders) gl.deleteShader(shader);
      if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(program));
    } catch (error) { window.LiquidMaterialStudy = { error: String(error) }; return; }
    const textures = {};
    try {
      for (const key of ['panel','capsule','circle']) {
        const image = new Image();
        let objectUrl;
        try {
          if(window.LiquidStudyTextures?.[key]) image.src=window.LiquidStudyTextures[key];
          else {
            const response=await fetch(new URL(`assets/glass/${key}.svg`,document.baseURI));
            if(!response.ok)throw Error(`Material ${key}: ${response.status}`);
            objectUrl=URL.createObjectURL(await response.blob());
            image.src=objectUrl;
          }
          await image.decode();
        } finally { if(objectUrl)URL.revokeObjectURL(objectUrl); }
        const texture = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true);
        gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
        // Mipmaps avoid sparkling when the high-resolution artwork is reduced to
        // a 29-DIP badge. WebGL 1 requires power-of-two dimensions for mipmaps.
        const upload = document.createElement('canvas');
        upload.width = key === 'circle' ? 512 : 1024; upload.height = 512;
        upload.getContext('2d').drawImage(image, 0, 0, upload.width, upload.height);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, upload);
        gl.generateMipmap(gl.TEXTURE_2D);
        textures[key] = texture;
      }
      gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
    } catch (error) { window.LiquidMaterialStudy = { error: String(error) }; return; }
    document.body.append(canvas);
    document.documentElement.dataset.liveMaterial = 'true';
    gl.useProgram(program);
    const buffer = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, buffer);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1,-1,1,-1,-1,1,1,1]), gl.STATIC_DRAW);
    const position = gl.getAttribLocation(program, 'a_position');
    gl.enableVertexAttribArray(position); gl.vertexAttribPointer(position, 2, gl.FLOAT, false, 0, 0);
    gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    const uniforms = Object.fromEntries(['size','paintSize','mouse','radius','bevel','energy','kind','tint','material','textured','border','sourceSlice','wave','sceneSize','origin','opacity'].map(name => [name, gl.getUniformLocation(program, 'u_' + name)]));
    const field=new window.BadgeHeightField();field.resize(innerWidth,innerHeight);
    const waveTexture=gl.createTexture();gl.bindTexture(gl.TEXTURE_2D,waveTexture);
    gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MIN_FILTER,gl.LINEAR);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_MAG_FILTER,gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_S,gl.CLAMP_TO_EDGE);gl.texParameteri(gl.TEXTURE_2D,gl.TEXTURE_WRAP_T,gl.CLAMP_TO_EDGE);
    const stats = { frames: 0, draws: 0, impulses: 0, pending: false, status: 'ready', dpr: 0, reason: 'initial' };
    const rendererInfo = gl.getExtension('WEBGL_debug_renderer_info');
    stats.renderer = gl.getParameter(rendererInfo ? rendererInfo.UNMASKED_RENDERER_WEBGL : gl.RENDERER);
    let raf = 0, lastFrame = -100, lastMove = -10000, pointer = [-10000,-10000], energy = 0, enabled = true, hovered = false;
    const tint = { green: [.16,.65,.40], yellow: [.64,.57,.39], orange: [.70,.51,.36], blocked: [.63,.67,.72], unknown: [.66,.74,.79] };

    function surfaces() {
      const list = [];
      const add = (selector, kind, radius, color, material, border = 0, opacity = 1) => {
        const el = document.querySelector(selector);
        if (!el || !el.getClientRects().length) return;
        const r = el.getBoundingClientRect();
        if (r.width <= 0 || r.height <= 0) return;
        list.push({ r, kind, radius: radius || r.height / 2, color: color || [.8,.9,.96], material, border, opacity });
      };
      add('.detail-card', 0, 15, null, 'panel', 22);
      add('#primary-section', 0, 12, null, 'panel', 16, .52);
      if (!document.getElementById('weekly-row')?.hidden) add('#weekly-section', 0, 12, null, 'panel', 16, .52);
      add('.capsule', 1, 0, null, document.documentElement.dataset.topmost === 'true' ? 'capsule' : 'circle');
      if (!document.getElementById('credit-button')?.hidden) {
        add('#credit-summary', 1, 0, null, 'capsule', 8, .62);
      }
      for (const [trackId, fillId] of [['primary-track','fill'],['weekly-track','weekly-fill']]) {
        add('#'+trackId, 2, 0, [.73,.85,.89]);
        const fill = document.getElementById(fillId);
        add('#'+fillId, 3, 0, tint[fill?.dataset.band] || tint.unknown);
      }
      return list;
    }
    function draw(now = performance.now()) {
      stats.pending = false; raf = 0;
      const glass = document.documentElement.dataset.theme === 'liquid';
      canvas.hidden = !glass || !enabled;
      if (!enabled || !glass || document.hidden) return;
      const dpr = Math.min(devicePixelRatio || 1, 2);
      const w = Math.max(1, Math.round(innerWidth * dpr)), h = Math.max(1, Math.round(innerHeight * dpr));
      if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
      stats.dpr = dpr;
      gl.disable(gl.SCISSOR_TEST); gl.clearColor(0,0,0,0); gl.clear(gl.COLOR_BUFFER_BIT);
      gl.enable(gl.SCISSOR_TEST);
      const clip = document.querySelector('.detail-card')?.getBoundingClientRect();
      const age = Math.max(0, (now - lastMove) / 1000);
      field.resize(innerWidth,innerHeight);
      if(age>4)field.clear();else if(field.energy>0)field.advance();
      energy=Math.max(0,1.-age/4);
      gl.activeTexture(gl.TEXTURE1);gl.bindTexture(gl.TEXTURE_2D,waveTexture);
      gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL,false);
      gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,field.nx,field.ny,0,gl.RGBA,gl.UNSIGNED_BYTE,field.pixels);
      gl.uniform1i(uniforms.wave,1);gl.uniform2f(uniforms.sceneSize,innerWidth,innerHeight);
      stats.waveEnergy=field.energy;stats.grid=[field.nx,field.ny];
      for (const { r, kind, radius, color, material, border, opacity } of surfaces()) {
        const pad=kind>1.5?6:0;
        const x = Math.round(r.left * dpr), y = h - Math.round((r.bottom+pad) * dpr);
        gl.viewport(x, y, Math.round(r.width*dpr), Math.round((r.height+pad*2)*dpr));
        if (clip && kind !== 0) gl.scissor(Math.round(clip.left*dpr),h-Math.round(clip.bottom*dpr),Math.round(clip.width*dpr),Math.round(clip.height*dpr));
        else gl.scissor(0,0,w,h);
        gl.uniform2f(uniforms.size, r.width, r.height);
        gl.uniform2f(uniforms.paintSize,r.width,r.height+pad*2);
        gl.uniform2f(uniforms.origin,r.left+r.width/2,innerHeight-r.top-r.height/2);
        gl.uniform2f(uniforms.mouse, hovered ? pointer[0]-r.left-r.width/2 : -r.width*.22, hovered ? r.top+r.height/2-pointer[1] : r.height*.28);
        gl.uniform1f(uniforms.radius, Math.min(radius, r.width/2-1, r.height/2-1));
        gl.uniform1f(uniforms.bevel, kind === 0 ? 14 : Math.max(1, r.height/2-1));
        gl.uniform1f(uniforms.energy, energy);
        gl.uniform1f(uniforms.kind, kind);
        gl.uniform3fv(uniforms.tint, color);
        gl.uniform1f(uniforms.textured, material ? 1 : 0);
        gl.uniform1f(uniforms.border, border);
        gl.uniform1f(uniforms.opacity, opacity);
        gl.uniform2f(uniforms.sourceSlice, material === 'panel' ? 180/1457 : 300/1788, material === 'panel' ? 180/912 : 300/710);
        gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, textures[material || 'panel']); gl.uniform1i(uniforms.material, 0);
        gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4); stats.draws++;
      }
      stats.frames++; lastFrame = now;
      if (field.energy>.00002 && age<4) schedule('wave');
    }
    function schedule(reason) {
      stats.reason = reason;
      if (raf || !enabled || document.hidden || document.documentElement.dataset.theme !== 'liquid') return;
      stats.pending = true;
      raf = requestAnimationFrame(now => { raf = 0; if (now-lastFrame < 32) schedule(reason); else draw(now); });
    }
    function stop() { cancelAnimationFrame(raf); raf = 0; stats.pending = false; energy = 0;field.clear(); }
    function movePointer(x,y) {
      if(!enabled||document.hidden||document.documentElement.dataset.theme!=='liquid')return;
      // Win32 may repeat WM_MOUSEMOVE after a repaint without cursor movement.
      if(x===pointer[0]&&y===pointer[1])return;
      const dx=hovered?x-pointer[0]:3,dy=hovered?pointer[1]-y:0;
      field.disturb(x,innerHeight-y,dx,dy);
      stats.impulses++;
      pointer = [x,y]; hovered = true; lastMove=performance.now(); schedule('pointer');
    }
    function leavePointer(){hovered=false;schedule('leave');}
    window.addEventListener('pointermove',event=>movePointer(event.clientX,event.clientY));
    document.documentElement.addEventListener('pointerleave',leavePointer);
    window.addEventListener('blur', () => { stop(); hovered = false; draw(); });
    document.addEventListener('visibilitychange', () => { if(document.hidden) stop(); else schedule('visible'); });
    window.addEventListener('resize', () => schedule('resize'));
    document.addEventListener('scroll', () => schedule('scroll'), { capture: true, passive: true });
    new ResizeObserver(() => schedule('layout')).observe(document.getElementById('app'));
    new MutationObserver(() => schedule('content')).observe(document.getElementById('app'), { childList: true, subtree: true, attributes: true, characterData: true });
    new MutationObserver(() => { stop(); canvas.hidden = document.documentElement.dataset.theme !== 'liquid' || !enabled; schedule('theme'); }).observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme','data-topmost'] });
    canvas.addEventListener('webglcontextlost', event => { event.preventDefault(); stop(); enabled=false; canvas.hidden = true; delete document.documentElement.dataset.liveMaterial; stats.status = 'context-lost; static fallback'; });
    window.BadgeLiquid = window.LiquidMaterialStudy = {
      stats,
      handleInput(input){if(input.kind==='move')movePointer(input.x,input.y);else if(input.kind==='leave')leavePointer();},
      drawOnce: () => { stop(); draw(); },
      setEnabled(value) { stop(); enabled = !!value; document.documentElement.dataset.liveMaterial = String(enabled); canvas.hidden = !enabled; schedule('toggle'); },
      sample(x,y) { draw(); const pixel = new Uint8Array(4); gl.readPixels(Math.round(x*stats.dpr), canvas.height-1-Math.round(y*stats.dpr), 1,1,gl.RGBA,gl.UNSIGNED_BYTE,pixel); return [...pixel]; }
    };
    schedule('initial');
  }
  const themeObserver=new MutationObserver(()=>requestAnimationFrame(start));
  themeObserver.observe(document.documentElement,{attributes:true,attributeFilter:['data-theme']});
  requestAnimationFrame(start);
})();
