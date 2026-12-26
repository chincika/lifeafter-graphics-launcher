'use strict';
(() => {
  const node = (tag, cls, text) => {
    const el = document.createElement(tag);
    if (cls) el.className = cls;
    if (text !== undefined) el.textContent = text;
    return el;
  };
  const icons = ['info','shield','check','layers','refresh'];
  function icon(key) {
    const svg = document.createElementNS('http://www.w3.org/2000/svg','svg');
    svg.setAttribute('aria-hidden','true');
    const use = document.createElementNS(svg.namespaceURI,'use');
    use.setAttribute('href','#i-'+key);
    svg.append(use);
    return svg;
  }
  function link(label, url, fallback) {
    let dest;
    try { dest = new URL(url); } catch { return fallback; }
    if (dest.protocol!=='https:' || dest.username || dest.password || url.length>2048) return fallback;
    if (!window.launcher?.openRichLink) return label+' ('+dest.href+')';
    const button=node('button','rt-link',label+' ↗ '+dest.host);
    button.type='button';
    button.title=dest.href;
    button.addEventListener('click',async () => {
      try { if (await window.launcher.openRichLink(dest.href)) return; } catch {}
      button.replaceWith(node('span','rt-url',dest.href));
    });
    return button;
  }
  // One pass, no HTML interpretation. Unknown or incomplete markup stays visible.
  function inline(parent, source) {
    const tokens=/\*\*([^*\n]+)\*\*|\*([^*\n]+)\*|__([^_\n]+)__|\[(color|size|font)=([a-zA-Z0-9#-]+)\]([^\[\]\n]+)\[\/\4\]|(!?)\[([^\]\n]{1,100})\]\(([^()\s]{1,2048})\)|:icon-([a-z]+):/g;
    let at=0;
    for(const m of source.matchAll(tokens)){
      parent.append(source.slice(at,m.index));
      let part=m[0];
      if(m[1]) part=node('strong','',m[1]);
      else if(m[2]) part=node('em','',m[2]);
      else if(m[3]) part=node('u','',m[3]);
      else if(m[4]){
        const type=m[4], value=m[5], text=m[6];
        const span=node('span','',text);
        if(type==='color' && /^#[0-9a-fA-F]{6}$/.test(value)) span.style.color=value;
        else if(type==='size' && /^(1[2-9]|2[0-4])$/.test(value)) span.style.fontSize=value+'px';
        else if((type==='color' && ['accent','warn','success'].includes(value)) ||
                (type==='font' && ['serif','sans','mono'].includes(value))) span.className='rt-'+value;
        part=span;
      }else if(m[7]){
        if(/^assets\/[a-zA-Z0-9_-]+\.(png|jpe?g|webp)$/.test(m[9])){
          part=node('img','rt-image');part.alt=m[8];part.src=m[9];
        }
      }else if(m[8]) part=link(m[8],m[9],m[0]);
      else if(icons.includes(m[10])) part=icon(m[10]);
      parent.append(part);
      at=m.index+m[0].length;
    }
    parent.append(source.slice(at));
  }
  function render(target, body, rich=false){
    const source=String(body??'');
    target.classList.toggle('rt-formatted',rich);
    target.replaceChildren();
    target.scrollTop=0;
    if(!rich){target.textContent=source;return;}
    let list;
    for(const line of source.split(/\r?\n/)){
      const step=/^(\d{1,3}\.|-) (.+)$/.exec(line);
      if(step){
        const tag=step[1]==='-'?'ul':'ol';
        if(list?.localName!==tag){list=node(tag);target.append(list);}
        const li=node('li');
        if(tag==='ol')li.value=parseInt(step[1],10);
        inline(li,step[2]); list.append(li);continue;
      }
      list=null;
      if(!line.trim())continue;
      if(line==='---'){target.append(node('hr'));continue;}
      const note=/^> (info|warn|success) (.+)$/.exec(line);
      if(note){
        const box=node('div','rt-note rt-'+note[1]), text=node('span');
        inline(text,note[2]);
        box.append(icon({info:'info',warn:'shield',success:'check'}[note[1]]),text);
        target.append(box);
      }else{
        const heading=line.startsWith('## ');
        const block=node(heading?'h4':'div');
        inline(block,heading?line.slice(3):line);target.append(block);
      }
    }
  }
  const marker=/^\[rich\]\r?\n/;
  window.dialogText=Object.freeze({
    render,
    notice(target,text){render(target,text.replace(marker,''),marker.test(text));},
    preview(text){
      if(!marker.test(text))return text;
      const box=node('div');
      render(box,text.replace(marker,''),true);
      return [...box.children].map(el=>el.textContent).join(' ');
    }
  });
})();