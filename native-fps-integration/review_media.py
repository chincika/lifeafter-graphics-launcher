import sys,struct
from pathlib import Path
w=Path(__file__).resolve().parents[4]
v=w/'current-npk-fps-analysis'
sys.path[:0]=[str(v/'vendor'),str(v),str(Path(__file__).resolve().parents[1]/'native-fps-integration')]
if len(sys.argv)>3:sys.path.insert(0,sys.argv[3])
import lz4.block
from scan_nxpk_strings import read_header,decrypt_aes_ecb
import lz4.block
from neox_marshal import read_module

import json,zlib
# Read-only regression inventory. Only use an isolated sample and the existing package reader.
contracts={
 'ui.PanelPlayerAvatarEdit':{'do_change_avatar':['taken_photo_data','upload_data']},
 'ui.PanelPlayerAvatarEditCombine':{'do_change_avatar':['taken_photo_data','upload_data']},
 'components.avatar.CaptureComp':{'on_capture':['capture_ctx','trigger_event','open']},
 'ui.utils.RecordVideoHelper':{'_on_stop_record_video':['last_video_path']},
 'ui.PanelSaveCapture':{'on_click_save_home_video':['shared_filename','upload'],'upload_home_video_cover':['video_cover_path','upload']},
 'ui.PanelBusinessCard':{'on_capture_upload_photo':['upload_data']},
 'ui.PanelCaptureBase':{'on_capture_upload_photo':['taken_photo_data']},
}
profile={}
for part,fn in zip(('base','overlay'),sys.argv[1:3],strict=True):
 p=Path(fn)
 pos,count=read_header(p)
 assert pos+count*48==p.stat().st_size
 index=decrypt_aes_ecb(p,pos,count*48)
 entries={}
 with p.open('rb') as f:
  for rec in struct.iter_unpack('<12I',index):
   if rec[7] not in (0,2) or rec[4]>20000000:continue
   if rec[2]<32 or rec[2]+rec[3]>pos:raise ValueError('record outside archive')
   f.seek(rec[2]);slot=f.read(rec[3])
   raw=lz4.block.decompress(slot,uncompressed_size=rec[4]) if rec[7]==2 else slot
   length=int.from_bytes(raw[:4],'little')
   if not 0<length<128:continue
   tag=raw[4:4+length].decode('ascii','ignore')
   if tag not in contracts:continue
   name,rr=read_module(raw)
   if name!=tag or tag in entries:raise ValueError('ambiguous module '+tag)
   for func,fields in contracts[name].items():
    funcs=[r for _,_,r in rr if r.fields['qualname'].value.split('.')[-1]==func]
    if len(funcs)!=1 or not set(fields).issubset(funcs[0].fields['names'].value):
     raise ValueError('needs review: '+name+'.'+func)
   entries[tag]=dict(position=rec[2],length=rec[3],crc=zlib.crc32(slot))
 profile[part]=dict(length=p.stat().st_size,entries=entries)
if set(profile['base']['entries'])!=set(contracts) or profile['overlay']['entries']:
 raise ValueError('package layout changed: review required')
print(json.dumps(profile,indent=2))
