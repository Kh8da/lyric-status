# Security

## Your Discord token

Lyric Status doesn't need a token unless you turn on **Custom status**. If you add one:

- Windows encrypts it for your account before it's saved in `%APPDATA%\LyricStatus\settings.ini`
- It's only ever sent to `discord.com`, to read and change your status
- **Never share your token with anyone.** It gives full access to your Discord account

Version 1 kept the token unencrypted in `.config.json`. If you used it, delete that file.

## Reporting issues

If you find a security issue, contact Kh8da directly at https://guns.lol/Pxrsa
