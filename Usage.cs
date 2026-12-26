using System;
using System.Diagnostics;
using System.IO;
using System.IO.MemoryMappedFiles;
using System.Net;
using System.Net.Http;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows.Forms;
using System.Collections.Generic;

internal static class Usage {
    const string Host="https://ifeafter-statistics-d9bh46973f08.api.tcloudbasegateway.com/";
    const string Version="3.5.1";
    static readonly string Home=Path.GetDirectoryName(Environment.GetEnvironmentVariable("LIFEAFTER_SAVED_ROOT_FILE")??"none");
    static string Local(string file){return Path.Combine(Home,file);}
    static bool Disabled(){return File.Exists(Local("停止使用统计.txt")) || Environment.GetEnvironmentVariable("LIFEAFTER_NO_STATS")=="1";}
    static bool Active(){
        if(String.IsNullOrEmpty(Home)||!Path.IsPathRooted(Home)||Disabled())return false;
        string directory=Path.GetFullPath(AppDomain.CurrentDomain.BaseDirectory).TrimEnd('\\');
        string folder=Path.GetFileName(directory);
        if(!folder.StartsWith("backend-",StringComparison.Ordinal)||
           !String.Equals(directory,Local(@"components\versions\"+folder),StringComparison.OrdinalIgnoreCase))return false;
        var state=new JavaScriptSerializer().Deserialize<Dictionary<string,object>>(File.ReadAllText(Local(@"components\state.json")));
        var active=(Dictionary<string,object>)state["active"];
        var backend=(Dictionary<string,object>)active["backend"];
        return folder.Equals(backend["directory"]) && Version.Equals(backend["baseVersion"]) && "apply".Equals(backend["action"]);
    }
    static string Name(){
        // Local IPC name only; never sent to the server.
        return @"Local\LifeAfter.Usage."+new DirectoryInfo(AppDomain.CurrentDomain.BaseDirectory).Name;
    }
    public static void Pulse(bool game){
        try {
            if(String.IsNullOrEmpty(Home)||Disabled())return;
            string name=Name();
            try {
                using(var map=MemoryMappedFile.OpenExisting(name,MemoryMappedFileRights.Write))
                using(var view=map.CreateViewAccessor(0,16,MemoryMappedFileAccess.Write)){
                    view.Write(0,game?1:0);
                    view.Write(8,DateTime.UtcNow.Ticks);
                }
                return;
            } catch(FileNotFoundException){}
            if(!Active())return;
            var info=new ProcessStartInfo(typeof(Usage).Assembly.Location,game?"--usage-session game":"--usage-session idle"){
                UseShellExecute=false, CreateNoWindow=true, RedirectStandardInput=true, RedirectStandardOutput=true, RedirectStandardError=true
            };
            using(var child=Process.Start(info)){}
        } catch(Exception){}
    }
    static string Identity(){
        string file=Local("usage-v1.dat");
        if(!File.Exists(file)){
            byte[] raw=new byte[24];
            using(var rng=RandomNumberGenerator.Create())rng.GetBytes(raw);
            var encrypted=ProtectedData.Protect(raw,null,DataProtectionScope.CurrentUser);
            using(var stream=new FileStream(file,FileMode.CreateNew,FileAccess.Write,FileShare.None))stream.Write(encrypted,0,encrypted.Length);
        }
        var id=ProtectedData.Unprotect(File.ReadAllBytes(file),null,DataProtectionScope.CurrentUser);
        if(id.Length!=24)throw new InvalidDataException();
        return BitConverter.ToString(id).Replace("-","").ToLowerInvariant();
    }
    internal sealed class Session {
        readonly HttpClient client;
        readonly string device;
        readonly JavaScriptSerializer json=new JavaScriptSerializer();
        string token;
        DateTime renew;
        string sid=Guid.NewGuid().ToString();
        long n;
        public Session(HttpClient http,string id){client=http;device=id;}
        string Post(string endpoint,object body,bool login){
            using(var request=new HttpRequestMessage(HttpMethod.Post,Host+endpoint)){
                request.Content=new StringContent(json.Serialize(body),Encoding.UTF8,"application/json");
                if(login)request.Headers.Add("x-device-id",device);
                else request.Headers.Authorization=new System.Net.Http.Headers.AuthenticationHeaderValue("Bearer",token);
                using(var result=client.SendAsync(request).GetAwaiter().GetResult()){
                    if(result.StatusCode==HttpStatusCode.Unauthorized||result.StatusCode==HttpStatusCode.Forbidden)token=null;
                    result.EnsureSuccessStatusCode();
                    return result.Content.ReadAsStringAsync().GetAwaiter().GetResult();
                }
            }
        }
        public void Send(bool game,bool online){
            if(!online && token==null)return;
            if(online && (token==null||DateTime.UtcNow>=renew)){
                var data=json.Deserialize<Dictionary<string,object>>(Post("auth/v1/signin/anonymously",new {},true));
                token=(string)data["access_token"];
                renew=DateTime.UtcNow.AddSeconds(Math.Max(30,Convert.ToInt32(data["expires_in"])-120));
            }
            if(online && Disabled())return;
            bool ok=json.Deserialize<bool>(Post("v1/rdb/rest/rpc/la_heartbeat",new {sid=sid,n=n++,ver=Version,game=game,online=online},false));
            if(!ok&&online){
                sid=Guid.NewGuid().ToString();n=0;
                throw new InvalidOperationException();
            }
        }
    }
    static void Notice(MemoryMappedViewAccessor pulse){
        string seen=Local("usage-notice-v1.txt");
        if(File.Exists(seen))return;
        using(var icon=new NotifyIcon()){
            icon.Icon=System.Drawing.SystemIcons.Information;
            icon.Text="明日之后画质启动器 · 使用统计";
            icon.BalloonTipClicked+=delegate {try{File.WriteAllText(Local("停止使用统计.txt"),"移除此文件可恢复统计");}catch{}};
            icon.Visible=true;
            icon.ShowBalloonTip(20000,"启动器使用统计已默认开启","向腾讯云发送随机标识、版本、在线及游戏运行状态。点击此通知可停止，或在 data 目录创建“停止使用统计.txt”。",ToolTipIcon.Info);
            var timer=Stopwatch.StartNew();
            while(timer.Elapsed.TotalSeconds<25&&!Disabled()){
                Application.DoEvents(); Thread.Sleep(200);
            }
            File.WriteAllText(seen,"使用统计默认开启。每五分钟通过 HTTPS 向腾讯云发送随机登录标识、启动器版本、会话序号、在线与游戏运行状态。服务端可见来源 IP。未上传角色、路径或硬件序列号。在此目录创建“停止使用统计.txt”即可停用。",Encoding.UTF8);
        }
    }
    public static void Run(bool game){
        try{
            if(!Active())return;
            using(var map=MemoryMappedFile.CreateNew(Name(),16))
            using(var pulse=map.CreateViewAccessor()){
                pulse.Write(0,game?1:0);pulse.Write(8,DateTime.UtcNow.Ticks);
                Notice(pulse);
                if(!Active())return;
                ServicePointManager.SecurityProtocol=SecurityProtocolType.Tls12;
                using(var http=new HttpClient(new HttpClientHandler{AllowAutoRedirect=false,UseCookies=false})){
                    http.Timeout=TimeSpan.FromSeconds(6);http.MaxResponseContentBufferSize=32768;
                    var session=new Session(http,Identity());
                    var clock=Stopwatch.StartNew();
                    long next=0,last=-30;
                    int failures=0;
                    bool sent=false;
                    try{
                        while(!Disabled()){
                            long age=DateTime.UtcNow.Ticks-pulse.ReadInt64(8);
                            if(age<0||age>TimeSpan.FromSeconds(45).Ticks)break;
                            long now=clock.ElapsedMilliseconds/1000;
                            bool playing=pulse.ReadInt32(0)!=0;
                            if(now>=next||(failures==0&&playing!=sent&&now-last>=15)){
                                if(!Active())break;
                                last=now;
                                try{session.Send(playing,true);sent=playing;failures=0;next=now+300;}
                                catch{failures=Math.Min(5,failures+1);next=now+Math.Min(300,15*(1<<failures));}
                            }
                            Thread.Sleep(1000);
                        }
                    }finally{if(!Disabled())session.Send(false,false);}
                }
            }
        }catch(Exception){}
    }
}
