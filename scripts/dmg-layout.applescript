-- Lays out the window of the disk image `dist-macos.sh` builds, as Finder
-- shows it when it is opened: the application on the left, the Applications
-- folder on the right, a background behind them, and no toolbar.
--
-- Run as `osascript scripts/dmg-layout.applescript "<volume name>"`. The
-- coordinates are in points and are the ones `scripts/make-dmg-background.py`
-- draws its arrow between: the icons are 128 points, centred on y = 190.
on run argv
  set diskName to item 1 of argv
  tell application "Finder"
    tell disk diskName
      open
      -- Finder has to index the background folder the shell just made
      -- before it can be named as a picture.
      delay 2
      set current view of container window to icon view
      set toolbar visible of container window to false
      set statusbar visible of container window to false
      set the bounds of container window to {100, 100, 760, 500}
      set viewOptions to the icon view options of container window
      set arrangement of viewOptions to not arranged
      set icon size of viewOptions to 128
      set text size of viewOptions to 12
      set background picture of viewOptions to file ".background:background.tiff"
      set position of item "rusto770.app" of container window to {165, 190}
      set position of item "Applications" of container window to {495, 190}
      update without registering applications
      delay 1
      close
    end tell
  end tell
end run
