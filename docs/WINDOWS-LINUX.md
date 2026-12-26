# Run the Linux program inside Windows

Start with [the Windows program](../README.md#set-it-up-on-windows). It’s unsigned. If Windows blocks it, keep your computer’s protection on.

You can run the Linux program inside Windows with WSL, a free Microsoft feature. Check these two things before you set it up.

- **Your computer.** You need Windows 11, or Windows 10 version 2004 or later,
  on an Intel or AMD processor. In **Settings**, **System**, **About**, the
  system type should say x64.
- **Your permission.** Windows asks for an administrator. On a work computer
  you may not be allowed. In that case use
  [ChatGPT](../README.md#set-it-up-in-chatgpt), which installs nothing.

1. Open the Start menu and type `PowerShell`. Right-click **Windows
   PowerShell** and choose **Run as administrator**.
2. Type this and press Enter.

   ```console
   wsl --install
   ```

3. Restart the computer when it finishes.
4. Open **Ubuntu** from the Start menu. When Ubuntu opens, create your Linux username and password if asked. The password stays invisible as you type.
5. In that Ubuntu window, follow [the Linux
   steps](../README.md#set-it-up-on-linux-or-a-mac).

If a step fails, Microsoft's guide is at
https://learn.microsoft.com/windows/wsl/install.

**Tested** on Linux.
