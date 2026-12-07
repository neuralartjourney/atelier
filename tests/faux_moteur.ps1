# Faux moteur pour les essais : il écoute sur un port et répond comme le serveur de Strata,
# sans modèle ni carte graphique. Lancé par les essais automatiques seulement.
param([int]$Port, [string]$Temoin = "", [int]$Lenteur = 0)

if ($Temoin) { Set-Content -LiteralPath $Temoin -Value "lance" }
$ecoute = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, $Port)
$ecoute.Start()
Write-Output "[strata] faux moteur pret sur le port $Port"
$utf8 = [System.Text.UTF8Encoding]::new($false)

function Envoyer($flux, [string]$texte) {
    $octets = $utf8.GetBytes($texte)
    $flux.Write($octets, 0, $octets.Length)
    $flux.Flush()
}

while ($true) {
    $client = $ecoute.AcceptTcpClient()
    try {
        $flux = $client.GetStream()
        # Les en-têtes, octet par octet, jusqu'à la ligne vide.
        $entete = [System.Text.StringBuilder]::new()
        while (-not $entete.ToString().EndsWith("`r`n`r`n")) {
            $o = $flux.ReadByte()
            if ($o -lt 0) { break }
            [void]$entete.Append([char]$o)
        }
        $texte = $entete.ToString()
        $longueur = 0
        if ($texte -match '(?im)^content-length:\s*(\d+)') { $longueur = [int]$Matches[1] }
        # Le corps de la demande est lu en entier puis ignoré.
        $tampon = New-Object byte[] 65536
        $reste = $longueur
        while ($reste -gt 0) {
            $n = $flux.Read($tampon, 0, [Math]::Min($tampon.Length, $reste))
            if ($n -le 0) { break }
            $reste -= $n
        }
        if ($texte.StartsWith("GET /health")) {
            $corps = '{"status":"ok","max_context":131072,"model":"faux-moteur","loaded":true,"service":"strata"}'
            Envoyer $flux "HTTP/1.1 200 OK`r`nContent-Type: application/json`r`nContent-Length: $($corps.Length)`r`nConnection: close`r`n`r`n$corps"
        }
        else {
            if ($Lenteur -gt 0) { Start-Sleep -Seconds $Lenteur }
            Envoyer $flux "HTTP/1.1 200 OK`r`nContent-Type: text/event-stream`r`nConnection: close`r`n`r`n"
            Envoyer $flux ('data: {"choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":null}]}' + "`n`n")
            Envoyer $flux ('data: {"choices":[{"index":0,"delta":{"content":"R' + [char]0xE9 + 'ponse du faux moteur."},"finish_reason":null}]}' + "`n`n")
            Envoyer $flux ('data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":10,"completion_tokens":5}}' + "`n`n")
            Envoyer $flux "data: [DONE]`n`n"
        }
    }
    catch { }
    finally { $client.Close() }
}
