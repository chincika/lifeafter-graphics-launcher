'use strict';
// Electron content bounds are in device-independent pixels. Do not apply Windows DPI a second time.
function attachLayout(win, overlay=true){
  let factor=0;
  function fit(){
    if(win.isDestroyed()||win.isMinimized())return;
    const [width,height]=win.getContentSize();
    if(!width||!height)return;
    const next=Math.max(0.85,Math.floor(Math.min(width/1280,height/820)*1000)/1000);
    if(factor===next && Math.abs(win.webContents.getZoomFactor()-next)<0.001)return;
    factor=next;
    win.webContents.setZoomFactor(next);
    if(overlay)win.setTitleBarOverlay({height:Math.round(52*next)});
  }
  win.on('resize',fit);
  win.on('restore',fit);
  win.webContents.on('did-finish-load',fit);
  win.webContents.on('zoom-changed',fit);
  fit();
}
module.exports={attachLayout};