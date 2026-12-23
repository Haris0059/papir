PAPIR - mali čitač PDF dokumenata / a small PDF reader

BOSANSKI
========
Pokretanje:
  reader [--title NASLOV] [--lang bs|en] [--theme light|dark] datoteka.pdf
  reader --version
Zadano: --lang bs, --theme light. Datoteka se pročita jednom i odmah zatvori.
PDFium biblioteka (libpdfium.so / pdfium.dll) mora ostati pored programa.

Izlazni kodovi:
  0  uredno zatvoren
  2  pogrešni argumenti
  3  datoteka se ne može pročitati ili nije ispravan PDF
  4  druga greška (npr. nema PDFium biblioteke ili se prozor ne može otvoriti)

Tipke:
  PgUp, PgDn      prethodna / sljedeća stranica
  Home, End       prva / posljednja stranica
  strelice        pomjeranje
  +, -            uvećanje / umanjenje
  Ctrl + točkić   uvećanje
  F10, Ctrl+P     štampanje
  Ctrl+S          čuvanje
  F1              pomoć
  Esc             zatvaranje dijaloga ili programa

Linux (Ubuntu 22.04 ili noviji), potrebni paketi:
  sudo apt install libx11-6 libx11-xcb1 libxcursor1 libxi6 libxrandr2 \
    libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libwayland-cursor0 \
    libwayland-egl1 libgl1 libegl1 libgl1-mesa-dri
  Za štampanje: libcups2 i CUPS. Za prozor "Sačuvaj": xdg-desktop-portal ili zenity
  (portal dolazi s desktop okruženjem).
Windows 10/11: ništa dodatno.

Licenca (LICENSE.md): besplatno za nekomercijalnu upotrebu i za interni rad firme.
Prodaja programa ili uključivanje u softver koji se prodaje nije dozvoljeno.
Licence uključenih dijelova su u folderu licenses/.
Provjera datoteka (Linux, Git Bash): sha256sum -c SHA256SUMS

ENGLISH
=======
Starting:
  reader [--title TITLE] [--lang bs|en] [--theme light|dark] file.pdf
  reader --version
Defaults: --lang bs, --theme light. The file is read once and closed at once.
The PDFium library (libpdfium.so / pdfium.dll) must stay beside the program.

Exit codes:
  0  closed normally
  2  wrong arguments
  3  the file cannot be read or is not a readable PDF
  4  any other error (e.g. no PDFium library or no window)

Keys:
  PgUp, PgDn      previous / next page
  Home, End       first / last page
  arrows          scroll
  +, -            zoom
  Ctrl + wheel    zoom
  F10, Ctrl+P     print
  Ctrl+S          save
  F1              help
  Esc             close the dialog or the program

Linux (Ubuntu 22.04 or newer), needed packages: see the apt line above.
  Printing: libcups2 and CUPS. The Save window: xdg-desktop-portal
  or zenity (the portal is part of a desktop environment).
Windows 10/11: nothing else.

Licence (LICENSE.md): free for noncommercial use and for a company's internal work.
Selling the program or including it in software that is sold is not allowed.
Licences of the included parts are in licenses/.
To check the files (Linux, Git Bash): sha256sum -c SHA256SUMS
