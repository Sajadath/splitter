$ErrorActionPreference="Stop"
Add-Type -AssemblyName System.Drawing
$sizes=16,20,24,32,40,48,64,96,128,256
$writer=[IO.BinaryWriter]::new([IO.File]::Create("$PSScriptRoot\Splitter.ico"))
$writer.Write([uint16]0)
$writer.Write([uint16]1)
$writer.Write([uint16]$sizes.Count)
$offset=6+16*$sizes.Count
$images=@()
foreach($n in $sizes){
    $bmp=[Drawing.Bitmap]::new($n,$n)
    $g=[Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode="AntiAlias"
    $g.PixelOffsetMode="HighQuality"
    $g.ScaleTransform($n/256,$n/256)
    $g.TranslateTransform(128,128)
    $g.ScaleTransform(.79,.79)
    $g.TranslateTransform(-128,-128)
    $ring=[Drawing.Pen]::new([Drawing.ColorTranslator]::FromHtml("#66CEFF"),21)
    $ring.StartCap="Round"
    $ring.EndCap="Round"
    $g.DrawArc($ring,-18,-18,292,292,111,318)
    function Branch($color,$x,$y,$dx) {
        $pen=[Drawing.Pen]::new([Drawing.ColorTranslator]::FromHtml($color),23)
        $pen.StartCap="Round"
        $pen.EndCap="Round"
        $pen.LineJoin="Round"
        $g.DrawLines($pen,[Drawing.Point[]]@([Drawing.Point]::new($x+$dx,$y),[Drawing.Point]::new($x,$y),[Drawing.Point]::new($x,$y+48)))
        $pen
    }
    $mint=Branch "#78ffe1" 201 65 -48
    $g.DrawLine($mint,200,66,155,111)
    $white=Branch "#66CEFF" 55 65 48
    $g.DrawLine($white,56,66,115,125)
    $g.DrawBezier($white,115,125,127,137,128,143,128,163)
    $g.DrawLine($white,128,163,128,272)
    $g.Dispose()
    $stream=[IO.MemoryStream]::new()
    $bmp.Save($stream,[Drawing.Imaging.ImageFormat]::Png)
    $bytes=$stream.ToArray()
    if($n -eq 256){[IO.File]::WriteAllBytes("$PSScriptRoot\Splitter.png",$bytes)}
    $images+=, $bytes
    $writer.Write([byte]($n%256))
    $writer.Write([byte]($n%256))
    $writer.Write([uint16]0)
    $writer.Write([uint16]1)
    $writer.Write([uint16]32)
    $writer.Write([int]$bytes.Length)
    $writer.Write([int]$offset)
    $offset+=$bytes.Length
    $bmp.Dispose()
}
foreach($bytes in $images){$writer.Write([byte[]]$bytes)}
$writer.Dispose()
