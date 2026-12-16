Jellied Eel: music and audiobooks for jailbroken Kindles

Installing without KPM: copy the "documents" and "jellied-eel" folders onto the Kindle's
USB drive, eject it, and open "Jellied Eel" from the library.

On the USB drive:
  music/                      your own music, one folder for each album
  audiobooks/                 your own books: an M4B or MP3, or a folder for each book
  jellied-eel/certificates/   certificates of your own servers (.pem, .crt, .cer, .der)
  jellied-eel/add-server.txt  adds a server without typing on the Kindle; see below
  jellied-eel/                everything you chose to keep

add-server.txt is read once, then deleted:
  type = jellyfin             (or navidrome, or audiobookshelf)
  address = music.example.com
  user = me
  password = secret

Settings and sign-ins are in /var/local/jellied-eel, which isn't on the USB drive.
To remove everything after uninstalling, delete that folder and jellied-eel on the USB drive.
