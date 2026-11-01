/* Small finite-difference wave surface. Inspired by the height/velocity/normal
 * separation in Evan Wallace's WebGL Water, implemented here with CPU arrays
 * for the widget-sized grid; no float-render-target extension is required.
 */
window.BadgeHeightField = class {
  constructor() { this.resize(1,1); }
  resize(width,height) {
    this.width=width;this.height=height;
    const nx=Math.max(20,Math.min(128,Math.ceil(width/2))),ny=Math.max(20,Math.min(128,Math.ceil(height/2)));
    if(nx===this.nx&&ny===this.ny)return;
    this.nx=nx;this.ny=ny;
    this.current=new Float32Array(nx*ny);this.previous=new Float32Array(nx*ny);this.next=new Float32Array(nx*ny);
    this.pixels=new Uint8Array(nx*ny*4);this.clear();
  }
  clear() { this.current.fill(0);this.previous.fill(0);this.next.fill(0);this.energy=0;this.encode(); }
  disturb(x,y,dx,dy) {
    const gx=x/this.width*this.nx,gy=y/this.height*this.ny;
    const radius=3.5,speed=Math.min(1,Math.hypot(dx,dy)/14);
    const minX=Math.max(1,Math.floor(gx-radius*2)),maxX=Math.min(this.nx-2,Math.ceil(gx+radius*2));
    const minY=Math.max(1,Math.floor(gy-radius*2)),maxY=Math.min(this.ny-2,Math.ceil(gy+radius*2));
    const direction=Math.hypot(dx,dy)||1;
    for(let row=minY;row<=maxY;row++)for(let col=minX;col<=maxX;col++){
      const px=col-gx,py=row-gy;
      // A moving dipole leaves a wake, instead of repeatedly painting a ring.
      const wake=(px*dx+py*dy)/(direction*radius);
      const impulse=Math.exp(-(px*px+py*py)/(radius*radius))*(.65+wake*.65)*(.12+speed*.16);
      this.current[row*this.nx+col]-=impulse;
    }
    this.energy=1;
  }
  advance() {
    const nx=this.nx,ny=this.ny;
    for(let step=0;step<2;step++){
      const h=this.current,p=this.previous,n=this.next;
      for(let row=1;row<ny-1;row++)for(let col=1;col<nx-1;col++){
        const i=row*nx+col;
        const lap=h[i-1]+h[i+1]+h[i-nx]+h[i+nx]-4*h[i];
        const boundary=Math.min(col,row,nx-1-col,ny-1-row);
        n[i]=(2*h[i]-p[i]+.20*lap)*(.955*Math.min(1,.88+boundary*.03));
      }
      this.previous=h;this.current=n;this.next=p;
    }
    this.encode();
  }
  encode() {
    const nx=this.nx,ny=this.ny,h=this.current,pixels=this.pixels;
    let energy=0;
    const byte=v=>Math.max(0,Math.min(255,Math.round(127.5+v*127.5)));
    for(let row=0;row<ny;row++)for(let col=0;col<nx;col++){
      const i=row*nx+col,o=i*4;
      const left=h[row*nx+Math.max(0,col-1)],right=h[row*nx+Math.min(nx-1,col+1)];
      const down=h[Math.max(0,row-1)*nx+col],up=h[Math.min(ny-1,row+1)*nx+col];
      pixels[o]=byte((right-left)*1.6);pixels[o+1]=byte((up-down)*1.6);
      pixels[o+2]=byte((left+right+down+up-4*h[i])*1.5);pixels[o+3]=255;
      energy=Math.max(energy,Math.abs(h[i]),Math.abs(h[i]-this.previous[i]));
    }
    this.energy=energy;
  }
};
