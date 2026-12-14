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
    $tile=[Drawing.Drawing2D.GraphicsPath]::new()
    $tile.AddArc(4,4,114,114,180,90)
    $tile.AddArc(138,4,114,114,270,90)
    $tile.AddArc(138,138,114,114,0,90)
    $tile.AddArc(4,138,114,114,90,90)
    $tile.CloseFigure()
    $g.FillPath([Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml("#1675ef")),$tile)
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
    $white=Branch "#ffffff" 55 65 48
    $g.DrawLine($white,56,66,115,125)
    $g.DrawBezier($white,115,125,127,137,128,143,128,163)
    $g.DrawLine($white,128,163,128,198)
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
