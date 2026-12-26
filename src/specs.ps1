# Reads what's inside this PC. Changes nothing and never goes online.
# Prints "#section" for each thing found, then "name<tab>value" lines. Whatever Windows doesn't
# know is left out.
#region Asking
# An odd answer to one question doesn't cost the others.
trap { continue }
function Ask($select, $space = 'root\cimv2') {
    try { Get-CimInstance -Query $select -Namespace $space -ErrorAction Stop } catch { }
}
function Say($section, $values) {
    "#$section"
    foreach ($name in $values.Keys) {
        $value = "$($values[$name])" -replace '\s+', ' '
        if ($value.Trim()) { "$name`t$($value.Trim())" }
    }
}
function Reg($path, $name) {
    try { (Get-ItemProperty -LiteralPath "HKLM:\$path" -Name $name -ErrorAction Stop).$name } catch { }
}
#endregion
function Day($date) { if ($date) { $date.ToString('yyyy-MM-dd') } }

foreach ($c in Ask 'SELECT Name, NumberOfCores, NumberOfLogicalProcessors, MaxClockSpeed, SocketDesignation FROM Win32_Processor') {
    Say 'cpu' ([ordered]@{ name = $c.Name; cores = $c.NumberOfCores; threads = $c.NumberOfLogicalProcessors; mhz = $c.MaxClockSpeed; socket = $c.SocketDesignation })
}

$slots = (Ask 'SELECT MemoryDevices FROM Win32_PhysicalMemoryArray' | Measure-Object MemoryDevices -Sum).Sum
Say 'slots' ([ordered]@{ count = $slots })
foreach ($m in Ask 'SELECT * FROM Win32_PhysicalMemory') {
    $speed = if ($m.ConfiguredClockSpeed) { $m.ConfiguredClockSpeed } else { $m.Speed }
    Say 'stick' ([ordered]@{ bytes = $m.Capacity; type = $m.SMBIOSMemoryType; speed = $speed; maker = $m.Manufacturer; part = $m.PartNumber })
}

# Windows' own answer stops at 4 GB. The driver's note in the registry doesn't.
$sizes = @{}
foreach ($k in Get-ChildItem 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}' -ErrorAction SilentlyContinue) {
    $name = $k.GetValue('DriverDesc'); $size = $k.GetValue('HardwareInformation.qwMemorySize')
    if ($name -and $size) { $sizes[$name] = $size }
}
foreach ($g in Ask 'SELECT * FROM Win32_VideoController') {
    $size = if ($sizes[$g.Name]) { $sizes[$g.Name] } else { $g.AdapterRAM }
    Say 'gpu' ([ordered]@{ name = $g.Name; bytes = $size; driver = $g.DriverVersion; date = Day $g.DriverDate; wide = $g.CurrentHorizontalResolution; tall = $g.CurrentVerticalResolution; hz = $g.CurrentRefreshRate; error = $g.ConfigManagerErrorCode })
}
$shapes = @{}
foreach ($s in Ask 'SELECT * FROM WmiMonitorBasicDisplayParams' 'root\wmi') { $shapes[$s.InstanceName] = $s }
foreach ($s in Ask 'SELECT * FROM WmiMonitorID' 'root\wmi') {
    $shape = $shapes[$s.InstanceName]
    $name = -join ($s.UserFriendlyName | Where-Object { $_ } | ForEach-Object { [char]$_ })
    Say 'screen' ([ordered]@{ name = $name; wide = $shape.MaxHorizontalImageSize; tall = $shape.MaxVerticalImageSize })
}

#region Disks
$storage = 'root\Microsoft\Windows\Storage'
foreach ($d in Ask 'SELECT * FROM MSFT_PhysicalDisk' $storage) {
    # Only administrators get an answer to this one.
    $use = try { Get-CimAssociatedInstance -InputObject $d -ResultClassName MSFT_StorageReliabilityCounter -ErrorAction Stop } catch { }
    Say 'disk' ([ordered]@{ id = $d.DeviceId; name = $d.FriendlyName; bytes = $d.Size; media = [int]$d.CimInstanceProperties['MediaType'].Value; bus = [int]$d.CimInstanceProperties['BusType'].Value; health = [int]$d.CimInstanceProperties['HealthStatus'].Value; wear = $use.Wear; hours = $use.PowerOnHours; celsius = $use.Temperature })
}
#endregion
$on = @{}
foreach ($p in Ask 'SELECT DiskNumber, DriveLetter FROM MSFT_Partition' $storage) {
    if ($p.DriveLetter -and [int]$p.DriveLetter) { $on["$($p.DriveLetter):"] = $p.DiskNumber }
}
foreach ($v in Ask 'SELECT * FROM Win32_LogicalDisk WHERE DriveType = 2 OR DriveType = 3') {
    if ($v.Size) { Say 'drive' ([ordered]@{ letter = $v.DeviceID; name = $v.VolumeName; bytes = $v.Size; free = $v.FreeSpace; disk = $on[$v.DeviceID] }) }
}

$nt = 'SOFTWARE\Microsoft\Windows NT\CurrentVersion'
$version = Reg $nt 'DisplayVersion'
if (-not $version) { $version = Reg $nt 'ReleaseId' }
foreach ($o in Ask 'SELECT * FROM Win32_OperatingSystem') {
    Say 'windows' ([ordered]@{ name = $o.Caption; version = $version; build = "$($o.BuildNumber).$(Reg $nt 'UBR')"; bits = $o.OSArchitecture; installed = Day $o.InstallDate; started = $o.LastBootUpTime.ToString('yyyy-MM-dd HH:mm'); secure = Reg 'SYSTEM\CurrentControlSet\Control\SecureBoot\State' 'UEFISecureBootEnabled' })
}
foreach ($l in Ask "SELECT LicenseStatus FROM SoftwareLicensingProduct WHERE ApplicationID = '55c92734-d682-4d71-983e-d6ec3f16059f' AND PartialProductKey IS NOT NULL") { Say 'license' ([ordered]@{ status = $l.LicenseStatus }) }
foreach ($l in Ask 'SELECT OA3xOriginalProductKey FROM SoftwareLicensingService') { Say 'key' ([ordered]@{ asked = 1; key = $l.OA3xOriginalProductKey }) }
# Only administrators get an answer to this one.
foreach ($v in Ask 'SELECT * FROM Win32_EncryptableVolume' 'root\cimv2\Security\MicrosoftVolumeEncryption') {
    if ($v.DriveLetter) { Say 'lock' ([ordered]@{ letter = $v.DriveLetter; on = $v.ProtectionStatus; state = $v.ConversionStatus }) }
}

foreach ($c in Ask 'SELECT Manufacturer, Model, Name, PCSystemType FROM Win32_ComputerSystem') { Say 'pc' ([ordered]@{ maker = $c.Manufacturer; model = $c.Model; name = $c.Name }) }
foreach ($b in Ask 'SELECT * FROM Win32_BIOS') { Say 'bios' ([ordered]@{ serial = $b.SerialNumber; version = $b.SMBIOSBIOSVersion; date = Day $b.ReleaseDate }) }
foreach ($b in Ask 'SELECT * FROM Win32_BaseBoard') { Say 'board' ([ordered]@{ maker = $b.Manufacturer; model = $b.Product }) }

# Only used when the battery itself doesn't answer.
foreach ($b in Ask 'SELECT * FROM Win32_Battery') {
    $new = (Ask 'SELECT * FROM BatteryStaticData' 'root\wmi' | Select-Object -First 1).DesignedCapacity
    $full = (Ask 'SELECT * FROM BatteryFullChargedCapacity' 'root\wmi' | Select-Object -First 1).FullChargedCapacity
    $cycles = (Ask 'SELECT * FROM BatteryCycleCount' 'root\wmi' | Select-Object -First 1).CycleCount
    Say 'cell' ([ordered]@{ charge = $b.EstimatedChargeRemaining; state = $b.BatteryStatus; minutes = $b.EstimatedRunTime; new = $new; full = $full; cycles = $cycles })
}

$net = 'root\StandardCimv2'
$addresses = @{}
foreach ($a in Ask 'SELECT InterfaceIndex, IPAddress FROM Win32_NetworkAdapterConfiguration WHERE IPEnabled = TRUE') { $addresses[[int]$a.InterfaceIndex] = $a.IPAddress | Select-Object -First 1 }
$online = @{}
foreach ($p in Ask 'SELECT * FROM MSFT_NetConnectionProfile' $net) { $online[[int]$p.InterfaceIndex] = [int]($p.CimInstanceProperties['IPv4Connectivity'].Value -eq 4 -or $p.CimInstanceProperties['IPv6Connectivity'].Value -eq 4) }
foreach ($a in Ask 'SELECT * FROM MSFT_NetAdapter WHERE HardwareInterface = TRUE' $net) {
    $i = [int]$a.InterfaceIndex
    Say 'network' ([ordered]@{ name = $a.InterfaceDescription; medium = [int]$a.CimInstanceProperties['NdisPhysicalMedium'].Value; connected = [int]($a.CimInstanceProperties['MediaConnectState'].Value -eq 1); online = $online[$i]; speed = $a.ReceiveLinkSpeed; address = $addresses[$i]; mac = $a.PermanentAddress })
}
exit 0
