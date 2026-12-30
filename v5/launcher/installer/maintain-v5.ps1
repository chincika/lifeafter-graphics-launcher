param(
  [Parameter(Mandatory=$true)][AllowEmptyString()][string]$Target,
  [string]$SetupFile,[string]$Payload,
  [ValidateSet('Install','Update','Uninstall')][string]$Mode='Install',
  [ValidateSet('0','1')][string]$UseDefault='0',
  [ValidateSet('0','1')][string]$QuietUninstall='0'
)
$ErrorActionPreference='Stop'
$Product='org.lifeafter.graphicslauncher'
$ProductName='明日之后画质启动器'
$Exe="$ProductName.exe"
$Uninstaller="Uninstall $ProductName.exe"
$Marker='.v5-install.ini'
$Key='HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\07122ce9-2e69-568a-b86c-28b264da7299'
$Names=@($Exe,$Uninstaller,'app-icon.png','app.ico','installed-background.png','support-coffee.png','LICENSE.txt','third-party-notices','media-tools','tools','maintain-v5.ps1','install-contract.json',$Marker)
$enc=New-Object System.Text.UTF8Encoding($false)
$lock=$null;$log=$null;$tx=$null;$old=@();$new=@();$newShortcuts=@();$oldShortcuts=@();$removedRun=@();$regBefore=$null;$regCreated=$false;$regTouched=$false;$committed=$false;$probeOwned=$null;$retainedProbe=$null;$recoveryRecord=$null;$recoveryPath=$null;$fixture=$false;$fixtureReg=''
function Safe-Path([string]$p) {
  if([string]::IsNullOrWhiteSpace($p)){throw 'Empty installation path'}
  $full=[IO.Path]::GetFullPath($p)
  if($full -notmatch '^[A-Za-z]:\\' -or $full -match '(?i)^[A-Za-z]:\\?$'){throw "Not a local directory"}
  if([IO.DriveInfo]::new($full.Substring(0,3)).DriveType -ne [IO.DriveType]::Fixed){throw 'Not a fixed local drive'}
  $q=$full
  while($q){
    if(Test-Path -LiteralPath $q){
      $item=Get-Item -LiteralPath $q -Force
      if(($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0){throw "Reparse point rejected: $q"}
    }
    $q=[IO.Path]::GetDirectoryName($q)
  }
  return $full.TrimEnd('\')
}
function Check-Tree([string]$p) {
  $item=Get-Item -LiteralPath $p -Force
  if(($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0){throw "Reparse point rejected: $p"}
  if($item.PSIsContainer){foreach($child in Get-ChildItem -LiteralPath $p -Force){Check-Tree $child.FullName}}
}
function Must-File([string]$p) {
  if(!(Test-Path -LiteralPath $p -PathType Leaf)){throw "Required file missing: $p"}
  Check-Tree $p
}
function Log([string]$s){if($log){[IO.File]::AppendAllText($log,("[{0:O}] {1}`r`n" -f [DateTime]::UtcNow,$s),$enc)}}
function Hash([string]$p) {
  Must-File $p
  $stream=[IO.File]::Open($p,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
  $sha=[Security.Cryptography.SHA256]::Create()
  try{return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-','').ToLowerInvariant()}
  finally{$sha.Dispose();$stream.Dispose()}
}
function Move-ItemExact([string]$src,[string]$dst){
  if(Test-Path -LiteralPath $dst){throw "Backup or destination collision: $dst"}
  if(Test-Path -LiteralPath $src -PathType Container){[IO.Directory]::Move($src,$dst)}else{[IO.File]::Move($src,$dst)}
}
function Atomic-Text([string]$path,[string]$text){
  $tmp=$path+'.'+[Guid]::NewGuid().ToString('N')+'.tmp'
  [IO.File]::WriteAllText($tmp,$text,$enc)
  if(Test-Path -LiteralPath $path){Check-Tree $path;[IO.File]::Replace($tmp,$path,($path+"."+[Guid]::NewGuid().ToString("N")+".previous"))}
  else{[IO.File]::Move($tmp,$path)}
}
function Read-Reg {
  if($fixture){
    if(!(Test-Path -LiteralPath $fixtureReg)){return $null}
    Must-File $fixtureReg
    if((Get-Item -LiteralPath $fixtureReg).Length -gt 65536){throw 'Fixture registration oversized'}
    $obj=Get-Content -LiteralPath $fixtureReg -Raw -Encoding UTF8|ConvertFrom-Json
    $map=@{};foreach($prop in $obj.PSObject.Properties){$map[$prop.Name]=$prop.Value};return $map
  }
  if(!(Test-Path -LiteralPath $Key)){return $null}
  $rk=Get-Item -LiteralPath $Key
  $map=@{};foreach($name in $rk.GetValueNames()){$map[$name]=$rk.GetValue($name,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)}
  return $map
}
function Registered-Root($r){
  if(!$r -or $r.DisplayVersion -notmatch '^[45]\.\d+\.\d+$'){throw 'Invalid registered version'}
  if([string]$r.DisplayName -notin @($ProductName,"$ProductName $($r.DisplayVersion)")){throw 'Wrong registered product'}
  $icon=([string]$r.DisplayIcon).Trim()
  $icon=($icon -replace ',0$','').Trim().Trim('"')
  if(!$icon -or [IO.Path]::GetFileName($icon) -cne $Exe){throw 'Wrong registered executable'}
  $root=Safe-Path ([IO.Path]::GetDirectoryName($icon))
  if($r.InstallLocation -and (Safe-Path ([string]$r.InstallLocation)) -ne $root){throw 'Conflicting registered paths'}
  $un=([string]$r.UninstallString).Trim()
  if($un -notmatch '^"([^"]+)"\s+/currentuser(?:\s+/S)?$' -or (Safe-Path $Matches[1]) -ne (Join-Path $root $Uninstaller)){throw 'Wrong registered uninstaller'}
  return $root
}
function Existing-Identity($r) {
  $bin=Join-Path $Target $Exe
  Must-File $bin
  Must-File (Join-Path $Target $Uninstaller)
  $path=Join-Path $Target $Marker
  if(Test-Path -LiteralPath $path){
    Must-File $path
    if((Get-Item -LiteralPath $path).Length -gt 4096){throw 'Oversized marker'}
    $m=[regex]::Match([IO.File]::ReadAllText($path).Trim(),'\A\[Installation\]\r?\nProduct=org\.lifeafter\.graphicslauncher\r?\nVersion=(5\.\d+\.\d+)\r?\nExeSHA256=([a-f0-9A-F]{64})\z')
    if(!$m.Success -or $m.Groups[1].Value -ne $r.DisplayVersion -or (Hash $bin) -ne $m.Groups[2].Value){throw 'V5 marker/version/digest mismatch'}
    $version=$m.Groups[1].Value
  }else{
    if($r.DisplayVersion -notmatch '^4\.\d+\.\d+$'){throw 'V5 marker missing'}
    $legacy=Join-Path $Target '.launcher-safe-uninstall-v1'
    Must-File $legacy
    if((Get-Item -LiteralPath $legacy).Length -gt 128 -or [IO.File]::ReadAllText($legacy).Trim() -cne 'lifeafter-safe-uninstall-v1'){throw 'Unrecognized legacy installation marker'}
    Must-File (Join-Path $Target 'resources\app.asar')
    $info=(Get-Item -LiteralPath $bin).VersionInfo
    if($info.ProductName -cne $ProductName -or $info.FileVersion -notin @($r.DisplayVersion,("$($r.DisplayVersion).0"))){throw 'Old executable product/version mismatch'}
    $version=[string]$r.DisplayVersion
  }
  # A locked executable is not modified and is never forcibly terminated.
  $probe=[IO.File]::Open($bin,[IO.FileMode]::Open,[IO.FileAccess]::ReadWrite,[IO.FileShare]::None);$probe.Dispose()
  return $version
}
function Write-Reg([string]$version) {
  $script:regTouched=$true
  $reg=@{DisplayName="$ProductName $version";DisplayVersion=$version;InstallLocation=$Target;DisplayIcon=((Join-Path $Target $Exe)+',0');Publisher='chincika';UninstallString=('"'+(Join-Path $Target $Uninstaller)+'" /currentuser');QuietUninstallString=('"'+(Join-Path $Target $Uninstaller)+'" /currentuser /S');NoModify=1;NoRepair=1}
  if($fixture){
    $map=@{};if($regBefore){foreach($k in $regBefore.Values.Keys){$map[$k]=$regBefore.Values[$k]}}
    foreach($k in $reg.Keys){$map[$k]=$reg[$k]}
    Atomic-Text $fixtureReg ($map|ConvertTo-Json -Compress -Depth 4)
    return
  }
  if(!(Test-Path -LiteralPath $Key)){New-Item -Path $Key -Force|Out-Null;$script:regCreated=$true}
  foreach($k in $reg.Keys){$type=if($reg[$k] -is [int]){'DWord'}else{'String'};New-ItemProperty -LiteralPath $Key -Name $k -Value $reg[$k] -PropertyType $type -Force|Out-Null}
}
function Restore-Reg {
  if(!$regTouched){return}
  if($fixture){
    if($regBefore){Atomic-Text $fixtureReg $regBefore.Text}
    elseif(Test-Path -LiteralPath $fixtureReg){Move-ItemExact $fixtureReg (Join-Path $tx 'failed-registration.json')}
    return
  }
  if($regCreated){Remove-Item -LiteralPath $Key -ErrorAction Stop;return}
  if(!(Test-Path -LiteralPath $Key)){New-Item -Path $Key -Force|Out-Null}
  $rk=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($Key.Substring(6),$true)
  try {foreach($name in $rk.GetValueNames()){if(!$regBefore.ContainsKey($name)){$rk.DeleteValue($name)}};foreach($name in $regBefore.Keys){$rk.SetValue($name,$regBefore[$name].Value,$regBefore[$name].Kind)}}finally{$rk.Dispose()}
}
function Remove-OwnedRun {
  if($fixture){return}
  $keyName='Software\Microsoft\Windows\CurrentVersion\Run'
  $rk=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($keyName,$true)
  if(!$rk){return}
  try{
    foreach($n in @('org.lifeafter.graphicslauncher','明日之后画质启动器','lifeafter-graphics-launcher','electron.app.lifeafter-graphics-launcher','com.squirrel.lifeafter-graphics-launcher.lifeafter-graphics-launcher','LifeAfterNativeV5')){
      $v=$rk.GetValue($n,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
      if($v -isnot [string]){continue}
      if($v -notmatch '^"([^"]+)"\s+--background$'){continue}
      if((Safe-Path $Matches[1]) -ne (Join-Path $Target $Exe)){continue}
      $kind=$rk.GetValueKind($n)
      $rk.DeleteValue($n,$false);$script:removedRun+=@(@{Name=$n;Value=$v;Kind=$kind})
    }
  }finally{$rk.Dispose()}
}
function Restore-OwnedRun {
  if(!$removedRun.Count){return}
  $rk=[Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Run',$true)
  if(!$rk){throw 'Run registration was removed by another process; retained transaction'}
  try{foreach($n in $removedRun){
    if($rk.GetValueNames() -contains $n.Name){throw 'Run registration changed during uninstall; retained transaction'}
    $rk.SetValue($n.Name,$n.Value,$n.Kind)
  }}finally{$rk.Dispose()}
}
function Shortcut-Paths {
  $w=New-Object -ComObject WScript.Shell
  return @((Join-Path ($w.SpecialFolders.Item('Desktop')) "$ProductName.lnk"),(Join-Path ($w.SpecialFolders.Item('Programs')) "$ProductName.lnk"))
}
function Create-Shortcuts {
  if($fixture){return}
  $w=New-Object -ComObject WScript.Shell
  foreach($p in Shortcut-Paths){
    if(Test-Path -LiteralPath $p){Must-File $p;$l=$w.CreateShortcut($p);if((Safe-Path $l.TargetPath) -ne (Join-Path $Target $Exe)){Log 'Existing unrelated shortcut retained'};continue}
    # Preserve the user's choice to omit an existing installation's shortcuts.
    if($existing){continue}
    $tmp=Join-Path ([IO.Path]::GetDirectoryName($p)) ('.lifeafter-'+[Guid]::NewGuid().ToString('N')+'.lnk')
    $l=$w.CreateShortcut($tmp);$l.TargetPath=Join-Path $Target $Exe;$l.WorkingDirectory=$Target;$l.IconLocation=(Join-Path $Target $Exe)+',0';$l.Save()
    Move-ItemExact $tmp $p;$script:newShortcuts+=@($p)
  }
}
# The native migration probe publishes exactly this bounded six-file schema.
# An absent-before, successful trusted probe plus time-bounded marker and file
# digest proof allows us to move only this transaction's new native snapshot.
function Probe-Proof([string]$dir,[long]$started,[long]$finished){
  if((Safe-Path $dir) -ne $dir -or !(Test-Path -LiteralPath $dir -PathType Container)){throw 'Native migration output is not a safe directory'}
  $expected=@('.v5-data-schema.json','settings.json','preferences.json','record.json','primary.json','history.json')
  $rows=@(Get-ChildItem -LiteralPath $dir -Force)
  if($rows.Count -ne $expected.Count -or @($rows|Where-Object {$_.PSIsContainer -or $_.Name -cnotin $expected}).Count){throw 'Unrecognized native migration output; preserve for inspection'}
  foreach($n in $expected){Must-File (Join-Path $dir $n)}
  $markerPath=Join-Path $dir '.v5-data-schema.json'
  if((Get-Item -LiteralPath $markerPath).Length -gt 65536){throw 'Native marker oversized'}
  $mark=Get-Content -LiteralPath $markerPath -Raw -Encoding UTF8|ConvertFrom-Json
  if($mark.schema -ne 1 -or $mark.product -cne 'lifeafter-native-v5' -or $mark.completed -ne $true -or !$mark.completedAt -or [long]$mark.completedAt -lt $started -or [long]$mark.completedAt -gt $finished){throw 'Native marker not owned by this probe'}
  $proof=@{};foreach($n in $expected){$proof[$n]=Hash (Join-Path $dir $n)}
  return $proof
}
function Retain-NewProbeData {
  if($dataExisted -or !(Test-Path -LiteralPath $dataV5)){return}
  if(!$probeOwned){throw 'New native data appeared without ownership proof; retained journal, no data moved'}
  $again=Probe-Proof $dataV5 $probeStarted $probeFinished
  foreach($n in $probeOwned.Keys){if($again[$n] -ne $probeOwned[$n]){throw 'Native data changed after probe; retained journal, no data moved'}}
  $script:retainedProbe=Join-Path $tx 'retained-new-v5-data'
  Move-ItemExact $dataV5 $retainedProbe
  Log 'Moved only this transaction-created native snapshot to retained backup so future V4 edits migrate again'
}
# Durable recovery evidence is kept on the installation volume, never in
# a network location. It describes exact managed files, not user data.
function Snapshot-Managed([string]$dir,[string[]]$names){
  $rows=New-Object System.Collections.Generic.List[object]
  foreach($name in $names){
    $path=Join-Path $dir $name
    if(!(Test-Path -LiteralPath $path)){continue}
    Check-Tree $path
    $all=@((Get-Item -LiteralPath $path -Force))
    if(Test-Path -LiteralPath $path -PathType Container){$all+=@(Get-ChildItem -LiteralPath $path -Force -Recurse)}
    foreach($item in $all){
      if($rows.Count -ge 8192){throw 'Managed file inventory exceeds safe bound'}
      $rel=$item.FullName.Substring($dir.Length+1)
      if($item.PSIsContainer){$rows.Add(@{path=$rel;kind='directory'})}
      else{$rows.Add(@{path=$rel;kind='file';length=$item.Length;sha256=(Hash $item.FullName)})}
    }
  }
  return @($rows|Sort-Object {$_.path})
}
function Registry-Manifest {
  if(!$regBefore){return @{present=$false}}
  if($fixture){return @{present=$true;mode='fixture-surrogate';rawJson=$regBefore.Text}}
  $rows=@()
  foreach($name in $regBefore.Keys|Sort-Object){
    $value=$regBefore[$name].Value;$kind=[string]$regBefore[$name].Kind
    if($kind -in @('Binary','None')){$value=[Convert]::ToBase64String([byte[]]$value)}
    elseif($kind -in @('DWord','QWord')){$value=[string]$value}
    elseif($kind -eq 'MultiString'){$value=@($value)}
    $rows+=@(@{name=$name;type=$kind;value=$value})
  }
  return @{present=$true;mode='HKCU';key=$Key;values=$rows}
}
function Persist-Recovery([string]$state){
  if(!$recoveryRecord -or !$recoveryPath){return}
  $recoveryRecord.state=$state
  $recoveryRecord.updatedAt=[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
  $recoveryRecord.retainedProbe=$retainedProbe
  $recoveryRecord.movedShortcuts=$oldShortcuts
  $recoveryRecord.createdShortcuts=$newShortcuts
  Atomic-Text $recoveryPath ($recoveryRecord|ConvertTo-Json -Depth 12 -Compress)
}
function Verify-Payload([string]$dir,$manifest) {
  $seen=@{}
  foreach($f in @($manifest.files)){
    $rel=[string]$f.path
    if(!$rel -or $rel -match '(^[\\/]|:|(?:^|[\\/])\.\.?(?:[\\/]|$))' -or $seen.ContainsKey($rel) -or $f.sha256 -notmatch '^[a-f0-9]{64}$'){throw 'Unsafe payload manifest'}
    $top=($rel -split '[\\/]')[0]
    if($top -notin $Names -or $top -in @($Marker,'install-contract.json',$Uninstaller)){throw 'Unexpected payload entry'}
    if($top -eq 'tools' -and ($rel.Replace('/','\') -notin @('tools\falcon\falcon-engine.exe','tools\falcon\falcon-wgc.exe','tools\falcon\THIRD-PARTY-NOTICES.txt'))){throw 'Unexpected tool payload'}
    $seen[$rel]=$true
    if((Hash (Join-Path $dir $rel)) -ne $f.sha256){throw "Invalid payload: $rel"}
  }
  if(!$seen.ContainsKey($Exe) -or $manifest.exeSHA256 -ne (Hash (Join-Path $dir $Exe))){throw 'Executable identity mismatch'}
  foreach($n in $Names|Where-Object {$_ -ne $Marker}){if(!(Test-Path -LiteralPath (Join-Path $dir $n))){throw "Missing required asset: $n"}}
  foreach($f in Get-ChildItem -LiteralPath $dir -File -Recurse -Force){
    $rel=$f.FullName.Substring($dir.Length+1)
    if(!$seen.ContainsKey($rel) -and $rel -notin @('install-contract.json',$Uninstaller)){throw "Unlisted asset: $rel"}
  }
  Must-File (Join-Path $dir $Uninstaller)
}
try {
  if($Mode -eq 'Uninstall'){$Target=Safe-Path $Target;$config=Join-Path $Target 'install-contract.json'}
  else{$Payload=Safe-Path $Payload;Check-Tree $Payload;$config=Join-Path $Payload 'install-contract.json'}
  Must-File $config
  $cfg=Get-Content -LiteralPath $config -Raw -Encoding UTF8|ConvertFrom-Json
  if($cfg.product -cne $Product -or $cfg.version -notmatch '^5\.\d+\.\d+$'){throw 'Invalid installer contract'}
  $fixture=[bool]$cfg.fixtureRoot
  if($fixture){
    $expected=Safe-Path ([string]$cfg.fixtureRoot)
    if($expected -notlike 'E:\Work\一键启动\临时文件\2026-12-30\V5-release-2141\安装演练\*'){throw 'Fixture target outside dated test workspace'}
    $fixtureReg=Safe-Path ([string]$cfg.fixtureRegistry)
    if($fixtureReg -ne (Join-Path ([IO.Path]::GetDirectoryName($expected)) 'fixture-registry.json')){throw 'Invalid fixture registration location'}
  }
  $record=Read-Reg
  if($null -ne $record){
    $registered=Registered-Root $record
    if($UseDefault -eq '1'){$Target=$registered}
    elseif((Safe-Path $Target) -ne $registered){throw 'Choose the original registered installation directory'}
  }elseif($Mode -ne 'Install'){throw 'No existing registration'}
  elseif($UseDefault -eq '1'){
    $Target=if($fixture){$expected}else{Join-Path $env:LOCALAPPDATA 'Programs\lifeafter-graphics-launcher'}
  }
  $Target=Safe-Path $Target
  if($fixture -and $Target -ne $expected){throw 'Wrong fixture installation path'}
  # Validate ownership before opening any files for write or touching registration.
  $existing=if($null -ne $record){Existing-Identity $record}else{$null}
  if(!$existing){
    if((Test-Path -LiteralPath $Target) -and @(Get-ChildItem -LiteralPath $Target -Force).Count -gt 0){throw 'Unrecognized nonempty installation; refused to write'}
  }elseif($Mode -ne 'Uninstall' -and [version]$cfg.version -lt [version]$existing){throw 'Downgrade rejected'}
  if($Mode -eq 'Uninstall' -and (!$existing -or $existing -notlike '5.*')){throw 'This uninstaller only removes verified V5'}
  $oldV4=$existing -like '4.*'
  if(Test-Path -LiteralPath (Join-Path $Target '.v5-install.pending')){throw 'Previous transaction incomplete; recover retained backup first'}
  if($Mode -ne 'Uninstall'){Verify-Payload $Payload $cfg}
  if($Mode -ne 'Uninstall' -and $existing -eq $cfg.version){
    Must-File $SetupFile
    $env:LA14_INSTALLED_ROOT=$Target
    $env:LA14_SETUP_FILE=$SetupFile
    $probe=Start-Process -FilePath (Join-Path $Payload $Exe) -ArgumentList '--verify-reinstall14' -WorkingDirectory $Payload -WindowStyle Hidden -PassThru
    if(!$probe.WaitForExit(90000) -or $probe.ExitCode -ne 0){throw 'Same-version setup requires a verified higher security build'}
  }
  foreach($n in $Names){
    $f=Join-Path $Target $n
    if(Test-Path -LiteralPath $f){
      Check-Tree $f
      if($oldV4 -and $n -notin @($Exe,$Uninstaller)){throw "Unrecognized existing file would be overwritten: $n"}
    }
  }
  if($existing -like '5.*'){
    # Protect user additions under managed directories: do not silently move
    # a foreign child merely because its containing directory is managed.
    $priorConfig=Join-Path $Target 'install-contract.json';Must-File $priorConfig
    $prior=Get-Content -LiteralPath $priorConfig -Raw -Encoding UTF8|ConvertFrom-Json
    if($prior.product -cne $Product -or $prior.version -ne $existing){throw 'Previous install contract mismatch'}
    $known=@{};foreach($f in @($prior.files)){$known[[string]$f.path]=$true}
    foreach($n in $Names){
      $q=Join-Path $Target $n
      if(Test-Path -LiteralPath $q -PathType Container){
        foreach($item in Get-ChildItem -LiteralPath $q -File -Recurse -Force){
          $rel=$item.FullName.Substring($Target.Length+1)
          if(!$known.ContainsKey($rel)){throw "Unknown file in managed directory, retained: $rel"}
        }
      }
    }
  }
  # If a V4 user already has a tools directory, it is not ours to move or replace.
  if($existing -and $existing -notlike '5.*' -and (Test-Path -LiteralPath (Join-Path $Target 'tools'))){throw 'Existing unowned tools folder retained; installation stopped before changes'}
  if($null -ne $record){
    if($fixture){$regBefore=@{Values=$record;Text=[IO.File]::ReadAllText($fixtureReg)}}
    else{$rk=Get-Item -LiteralPath $Key;$regBefore=@{};foreach($k in $rk.GetValueNames()){$regBefore[$k]=@{Value=$rk.GetValue($k,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames);Kind=$rk.GetValueKind($k)}}}
  }
  if($Mode -eq 'Uninstall'){
    if($fixture){throw 'Fixture uninstall intentionally disabled'}
    if($QuietUninstall -ne '1'){Add-Type -AssemblyName System.Windows.Forms; if([Windows.Forms.MessageBox]::Show('卸载启动器？保留用户数据和程序备份。',$ProductName,'YesNo','Question') -ne 'Yes'){exit 2}}
  }
  if(!(Test-Path -LiteralPath $Target)){[IO.Directory]::CreateDirectory($Target)|Out-Null}
  $lockPath=Join-Path $Target '.v5-install.lock'
  if(Test-Path -LiteralPath $lockPath){Check-Tree $lockPath}
  $lock=[IO.File]::Open($lockPath,[IO.FileMode]::OpenOrCreate,[IO.FileAccess]::ReadWrite,[IO.FileShare]::None)
  $log=Join-Path $Target '.v5-install.log'
  if(Test-Path -LiteralPath $log){Check-Tree $log}
  $pending=Join-Path $Target '.v5-install.pending'
  if(Test-Path -LiteralPath $pending){throw 'Previous transaction incomplete'}
  $tx=Join-Path $Target ('.v5-backup-'+[DateTime]::UtcNow.ToString('yyyyMMddHHmmssfff')+'-'+[Guid]::NewGuid().ToString('N').Substring(0,8))
  [IO.Directory]::CreateDirectory($tx)|Out-Null
  $dataV5=Join-Path $Target 'data\v5'
  $dataExisted=Test-Path -LiteralPath $dataV5
  [IO.File]::WriteAllText($pending,(@{mode=$Mode;backup=$tx;oldVersion=$existing;newVersion=$cfg.version;dataV5Existed=$dataExisted}|ConvertTo-Json -Compress),$enc)
  Log "Prepared $Mode $($cfg.version); backup $tx"
  $recoveryPath=Join-Path $tx 'recovery-manifest.json'
  $recoveryRecord=@{schema=1;product=$Product;root=$Target;transaction=$tx;mode=$Mode;oldVersion=$existing;newVersion=$cfg.version;oldFiles=@(Snapshot-Managed $Target $Names);priorRegistry=(Registry-Manifest);dataV5Existed=$dataExisted;newFiles=@();createdAt=[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()}
  Persist-Recovery 'prepared'
  if($Mode -ne 'Uninstall'){
    $stage=Join-Path $tx 'staged-new';[IO.Directory]::CreateDirectory($stage)|Out-Null
    foreach($n in $Names|Where-Object {$_ -ne $Marker}){Copy-Item -LiteralPath (Join-Path $Payload $n) -Destination (Join-Path $stage $n) -Recurse}
    Verify-Payload $stage $cfg
    $unHash=Hash (Join-Path $stage $Uninstaller)
    $recoveryRecord.stagedNew=@(Snapshot-Managed $stage $Names);Persist-Recovery "staged"
  }
  foreach($n in $Names){
    if($n -eq $Marker){continue}
    $dest=Join-Path $Target $n;$saved=Join-Path $tx $n
    if(Test-Path -LiteralPath $dest){Move-ItemExact $dest $saved;$old+=@($n)}
    if($Mode -ne 'Uninstall'){
      Move-ItemExact (Join-Path $stage $n) $dest;$new+=@($n)
      if($fixture -and $cfg.injectFailureAfter -eq $n){throw 'Fixture: injected transaction failure'}
    }
  }
  $markerPath=Join-Path $Target $Marker
  if(Test-Path -LiteralPath $markerPath){Move-ItemExact $markerPath (Join-Path $tx $Marker);$old+=@($Marker)}
  if($Mode -eq 'Uninstall'){
    $regTouched=$true
    if((Get-Item -LiteralPath $Key).SubKeyCount -ne 0){throw 'Unexpected uninstall subkeys'}
    Remove-Item -LiteralPath $Key
    Remove-OwnedRun
    # Uninstall only shortcuts that still reference this exact launcher.
    $w=New-Object -ComObject WScript.Shell
    foreach($sp in Shortcut-Paths){if(Test-Path -LiteralPath $sp){Must-File $sp;$l=$w.CreateShortcut($sp);if((Safe-Path $l.TargetPath) -eq (Join-Path $Target $Exe)){ $savedShortcut=Join-Path $tx ('shortcut-'+[Guid]::NewGuid().ToString('N')+'.lnk');Move-ItemExact $sp $savedShortcut;$oldShortcuts+=@(@{Source=$sp;Backup=$savedShortcut})}}}
  }else{
    foreach($f in $cfg.files){if((Hash (Join-Path $Target $f.path)) -ne $f.sha256){throw 'Post-copy verification failed'}}
    if((Hash (Join-Path $Target $Uninstaller)) -ne $unHash){throw 'Uninstaller post-copy verification failed'}
    $markerText="[Installation]`r`nProduct=$Product`r`nVersion=$($cfg.version)`r`nExeSHA256=$($cfg.exeSHA256)`r`n"
    [IO.File]::WriteAllText($markerPath,$markerText,$enc);$new+=@($Marker)
    Write-Reg $cfg.version
    $check=Read-Reg
    if((Registered-Root $check) -ne $Target -or (Existing-Identity $check) -ne $cfg.version){throw 'Committed identity not verified'}
    # Native data migration probe is a no-window entry, before accepting success.
    if(!$dataExisted -and (Test-Path -LiteralPath $dataV5)){throw 'Native data appeared before probe; refused to adopt'}
    $probeStarted=[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $child=Start-Process -FilePath (Join-Path $Target $Exe) -ArgumentList '--migration-probe' -WorkingDirectory $Target -PassThru -WindowStyle Hidden
    if(!$child.WaitForExit(90000)){try{$child.Kill();$child.WaitForExit()}catch{};throw 'Migration probe timeout'}
    $probeFinished=[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    if($child.ExitCode -ne 0){throw "Migration probe failed ($($child.ExitCode))"}
    if(!$dataExisted){
      if(Test-Path -LiteralPath $dataV5){$probeOwned=Probe-Proof $dataV5 $probeStarted $probeFinished}
      elseif(!$fixture){throw 'Migration probe did not publish native data'}
    }
    if($fixture -and $cfg.injectFailureAfter -eq '__probe__'){throw 'Fixture: injected failure after successful migration probe'}
    Create-Shortcuts
  }
  [IO.File]::WriteAllText((Join-Path $tx 'probe-data-state.json'),(@{dataV5Existed=$dataExisted;dataV5Present=(Test-Path -LiteralPath $dataV5);retained=$true}|ConvertTo-Json -Compress),$enc)
  $recoveryRecord.newFiles=@(Snapshot-Managed $Target $Names)
  $recoveryRecord.backupFiles=@(Snapshot-Managed $tx $Names)
  $recoveryRecord.resultRegistry=Read-Reg
  Persist-Recovery "committed"
  [IO.File]::Delete($pending);$committed=$true;Log "Committed $Mode $($cfg.version)"
  exit 0
}catch{
  $failure=$_.Exception.Message
  try{Log "FAILED: $failure"}catch{}
  Write-Host $failure
  if($tx -and !$committed){
    try{
      $quarantine=Join-Path $tx 'failed-new';[IO.Directory]::CreateDirectory($quarantine)|Out-Null
      foreach($sp in $newShortcuts){if(Test-Path -LiteralPath $sp){Move-ItemExact $sp (Join-Path $quarantine ('shortcut-'+[Guid]::NewGuid().ToString('N')+'.lnk'))}}
      foreach($n in $new){$dest=Join-Path $Target $n;if(Test-Path -LiteralPath $dest){Move-ItemExact $dest (Join-Path $quarantine $n)}}
      foreach($n in $old){Move-ItemExact (Join-Path $tx $n) (Join-Path $Target $n)}
      foreach($sp in $oldShortcuts){Move-ItemExact $sp.Backup $sp.Source}
      Restore-Reg
      Restore-OwnedRun
      Retain-NewProbeData
      [IO.File]::WriteAllText((Join-Path $tx 'probe-data-state.json'),(@{dataV5Existed=$dataExisted;dataV5Present=(Test-Path -LiteralPath $dataV5);retainedNewSnapshot=$retainedProbe;retained=$true;rollback=$true}|ConvertTo-Json -Compress),$enc)
      Persist-Recovery "rolled-back"
      [IO.File]::Delete((Join-Path $Target '.v5-install.pending'));Log 'Rollback completed; prior version restored; data and staged backups retained'
    }catch{try{Log ('Rollback incomplete; retained journal and backup: '+$_.Exception.Message)}catch{};exit 18}
  }
  exit 17
}finally{if($lock){$lock.Dispose()}}