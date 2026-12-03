const img=document.querySelector('#frame'), focus=document.querySelector('#focus'), viewport=document.querySelector('main');
const keyboardToggle=document.querySelector('#keyboard-toggle'),keyboardPanel=document.querySelector('#keyboard-panel'),appText=document.querySelector('#app-text');
const keyboardClose=document.querySelector('#keyboard-close'),fitButton=document.querySelector('#fit-app');
const scrollTopButton=document.querySelector('#scroll-top'),scrollUpButton=document.querySelector('#scroll-up'),scrollDownButton=document.querySelector('#scroll-down');
let busy=false,last='',zoom=1,panX=0,panY=0,touchGesture=null,lastFrameSize='';
const touchInputDevice=window.matchMedia('(pointer: coarse)').matches||navigator.maxTouchPoints>0;
const activePointers=new Map(),MIN_ZOOM=1,MAX_ZOOM=6,MOVE_THRESHOLD=5;
function shouldFocusTextCapture(pointerType){return !touchInputDevice&&pointerType!=='touch';}

function refresh(){if(!busy){busy=true;img.src='/frame.jpg?'+Date.now();}}
img.onload=()=>{
  const size=`${img.naturalWidth}x${img.naturalHeight}`;
  if(lastFrameSize&&lastFrameSize!==size){zoom=1;panX=0;panY=0;}
  lastFrameSize=size;busy=false;applyTransform();
};
img.onerror=()=>busy=false;
refresh();setInterval(refresh,450);
window.addEventListener('resize',()=>{zoom=1;panX=0;panY=0;applyTransform();});

function send(data){return fetch('/input',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(data)}).catch(()=>null);}
// Send wheel input over the app's content area near the top, avoiding the
// embedded native map WebView that can consume scrolls at the center of a page.
function scrollApp(dy,dx=0){send({kind:'scroll',x:.5,y:.12,dx,dy});}
async function scrollAppToTop(){
  // Quartz ignores extremely large wheel deltas. Send bounded steps so Top
  // works at any position and across the app's nested scroll containers.
  for(let step=0;step<20;step++){
    const response=await send({kind:'scroll',x:.5,y:.12,dx:0,dy:-600});
    if(!response?.ok)return;
  }
}
async function clearFocusedField(){
  const response=await send({kind:'clear'});
  if(response?.ok)return;
  // Older bridge processes do not know the clear action; repeated backspaces
  // keep this page usable until that bridge process is restarted.
  for(let offset=0;offset<512;offset+=32){
    await Promise.all(Array.from({length:32},()=>send({kind:'key',key:'backspace'})));
  }
}
keyboardToggle.addEventListener('click',()=>{
  keyboardPanel.hidden=false;keyboardToggle.setAttribute('aria-expanded','true');
  appText.focus();
});
keyboardClose.addEventListener('click',()=>{
  keyboardPanel.hidden=true;keyboardToggle.setAttribute('aria-expanded','false');keyboardToggle.focus();
});
fitButton.addEventListener('click',()=>{
  zoom=1;panX=0;panY=0;applyTransform();
  scrollAppToTop();
  fitButton.textContent='Full window';setTimeout(()=>fitButton.textContent='Fit full window',1200);
});
scrollTopButton.addEventListener('click',scrollAppToTop);
scrollUpButton.addEventListener('click',()=>scrollApp(-360));
scrollDownButton.addEventListener('click',()=>scrollApp(360));
keyboardPanel.addEventListener('submit',e=>{
  e.preventDefault();const value=appText.value;
  if(value)send({kind:'text',text:value});else clearFocusedField();
  appText.value='';appText.focus();
});
appText.addEventListener('keydown',e=>{
  if(e.key==='Enter'){e.preventDefault();keyboardPanel.requestSubmit();}
});

function pos(e){
  const r=viewport.getBoundingClientRect(),cx=r.left+r.width/2,cy=r.top+r.height/2;
  const x=(e.clientX-cx-panX)/zoom+img.offsetWidth/2;
  const y=(e.clientY-cy-panY)/zoom+img.offsetHeight/2;
  return{x:x/img.offsetWidth,y:y/img.offsetHeight};
}
function applyTransform(){
  const limitX=Math.max(0,(img.offsetWidth*zoom-viewport.clientWidth)/2);
  const limitY=Math.max(0,(img.offsetHeight*zoom-viewport.clientHeight)/2);
  panX=Math.max(-limitX,Math.min(limitX,panX));panY=Math.max(-limitY,Math.min(limitY,panY));
  img.style.setProperty('--zoom',zoom);img.style.setProperty('--pan-x',panX+'px');img.style.setProperty('--pan-y',panY+'px');
}
function midpoint(a,b){return{x:(a.x+b.x)/2,y:(a.y+b.y)/2};}
function distance(a,b){return Math.hypot(a.x-b.x,a.y-b.y);}
function zoomAround(nextZoom,oldZoom,oldPanX,oldPanY,oldPoint,newPoint){
  const bounds=viewport.getBoundingClientRect(),cx=bounds.left+bounds.width/2,cy=bounds.top+bounds.height/2,ratio=nextZoom/oldZoom;
  panX=newPoint.x-cx-(oldPoint.x-cx-oldPanX)*ratio;
  panY=newPoint.y-cy-(oldPoint.y-cy-oldPanY)*ratio;
  zoom=nextZoom;applyTransform();
}
function beginPinch(){
  const [a,b]=Array.from(activePointers.values()).slice(0,2),mid=midpoint(a,b);
  touchGesture.pinch={distance:Math.max(1,distance(a,b)),mid,zoom,panX,panY};
  touchGesture.moved=true;
}
function updatePinch(){
  const [a,b]=Array.from(activePointers.values()).slice(0,2),pinch=touchGesture.pinch;
  if(!pinch)return;
  const mid=midpoint(a,b),nextZoom=Math.max(MIN_ZOOM,Math.min(MAX_ZOOM,pinch.zoom*distance(a,b)/pinch.distance));
  zoomAround(nextZoom,pinch.zoom,pinch.panX,pinch.panY,pinch.mid,mid);
}
viewport.addEventListener('pointerdown',e=>{
  if(e.target instanceof Element&&e.target.closest('[data-mirror-control]'))return;
  e.preventDefault();viewport.setPointerCapture(e.pointerId);
  if(activePointers.size===0)touchGesture={moved:false,pinch:null};
  activePointers.set(e.pointerId,{x:e.clientX,y:e.clientY,startX:e.clientX,startY:e.clientY,button:e.button,pointerType:e.pointerType});
  if(activePointers.size===2)beginPinch();
});
viewport.addEventListener('pointermove',e=>{
  const point=activePointers.get(e.pointerId);if(!point)return;
  const dx=e.clientX-point.x,dy=e.clientY-point.y;point.x=e.clientX;point.y=e.clientY;
  if(activePointers.size>=2){if(!touchGesture.pinch)beginPinch();updatePinch();return;}
  if(!touchGesture.moved&&Math.hypot(e.clientX-point.startX,e.clientY-point.startY)>MOVE_THRESHOLD)touchGesture.moved=true;
  if(!touchGesture.moved)return;
  if(point.pointerType==='touch'&&zoom<=1.001){
    // A finger swipe anywhere outside the controls scrolls the live app.
    scrollApp(-dy,-dx);
  }else{
    // Pinch to enlarge the captured window, then drag the enlarged frame.
    panX+=dx;panY+=dy;applyTransform();
  }
});
function finishPointer(e){
  const point=activePointers.get(e.pointerId);if(!point)return;
  point.x=e.clientX;point.y=e.clientY;
  if(activePointers.size===1&&!touchGesture.moved){
    const r=img.getBoundingClientRect();
    if(e.clientX>=r.left&&e.clientX<=r.right&&e.clientY>=r.top&&e.clientY<=r.bottom){
      // Focusing this hidden input opens the mobile browser's software keyboard.
      // The mirrored window is only an image, so text entry on touch devices is
      // explicit through the visible Keyboard control instead.
      if(shouldFocusTextCapture(point.pointerType))focus.focus({preventScroll:true});
      const p=pos(e),button=point.button;send({kind:'down',...p,button});send({kind:'up',...p,button});
    }
  }
  activePointers.delete(e.pointerId);
  if(activePointers.size===0)touchGesture=null;
}
viewport.addEventListener('pointerup',e=>{e.preventDefault();finishPointer(e);});
viewport.addEventListener('pointercancel',e=>{activePointers.delete(e.pointerId);if(activePointers.size===0)touchGesture=null;});

// TV remotes send directional keys rather than wheel events. Forward vertical
// navigation as scroll while leaving the on-screen text keyboard alone.
window.addEventListener('keydown',e=>{
  if(!keyboardPanel.hidden)return;
  if(e.target instanceof HTMLInputElement||e.target instanceof HTMLTextAreaElement||e.target?.isContentEditable)return;
  const key=e.key||({40:'ArrowDown',38:'ArrowUp',34:'PageDown',33:'PageUp',36:'Home',35:'End'}[e.keyCode]||'');
  const scrollBy={ArrowDown:90,Down:90,ArrowUp:-90,Up:-90,PageDown:600,PageUp:-600,Home:-10000,End:10000,' ':600,Spacebar:600}[key];
  if(scrollBy===undefined)return;
  e.preventDefault();e.stopPropagation();scrollApp(scrollBy);
},{capture:true});

document.addEventListener('wheel',e=>{
  const r=viewport.getBoundingClientRect();if(e.clientX<r.left||e.clientX>r.right||e.clientY<r.top||e.clientY>r.bottom)return;
  e.preventDefault();
  if(e.ctrlKey){const next=Math.max(MIN_ZOOM,Math.min(MAX_ZOOM,zoom*Math.exp(-e.deltaY*.002)));zoomAround(next,zoom,panX,panY,{x:e.clientX,y:e.clientY},{x:e.clientX,y:e.clientY});}
  else scrollApp(e.deltaY,e.deltaX);
},{capture:true,passive:false});

focus.addEventListener('keydown',e=>{const keys={Backspace:'backspace',Enter:'enter',Tab:'tab',Escape:'escape',ArrowUp:'up',ArrowDown:'down',ArrowLeft:'left',ArrowRight:'right',Delete:'delete'};if(keys[e.key]){e.preventDefault();send({kind:'key',key:keys[e.key],mods:{shift:e.shiftKey,ctrl:e.ctrlKey,alt:e.altKey,meta:e.metaKey}});}});
focus.addEventListener('input',e=>{const v=focus.value;let added=v.startsWith(last)?v.slice(last.length):v;if(e.inputType==='insertFromPaste')added=e.data||added;if(added)send({kind:'text',text:added});last='';focus.value='';});
focus.addEventListener('beforeinput',()=>{last='';});
