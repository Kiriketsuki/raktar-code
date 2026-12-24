# Checks by hand

This script is for one person with a Windows PC. You do not need to know the code. It covers what an automatic test cannot show: a real screen, the real Windows and a real agent.

| Part | Steps | Minutes |
|:--|:--|--:|
| Before you start | | 7 |
| 1. The way of a new user | 1 to 34 | 13 |
| 2. The window, the screen and the connection | 35 to 53 | 17 |
| 3. A real agent | 54 to 61 | 7 |

- **The whole run** has all steps. It takes about 45 minutes. Do it before the first release and after a large change.
- **The short run** has the steps with the mark **S** only. It takes less than 15 minutes. Do it before each release.

The results go into [issue 182](https://github.com/Kiriketsuki/raktar-code/issues/182). The table for them stands at the end of this page.

## How to read a step

Each step names one thing to do. The line below it says what you must see. The signs in brackets, such as 08 B2, name a rule in the folder `docs/specs`. You do not need them.

Some parts begin with a sentence that has no number. Do what it says before the first step of this part. In a short run, do it only when it has the mark **S**.

A step passes only when you see everything that its line names. When a step fails, write one sentence on what you saw. Then go on with the next step.

These words stand in the steps:

- **Top bar**: the strip at the upper edge of the window, with the title and the three window buttons.
- **Sidebar**: the list of threads at the left side.
- **Thread**: one conversation with an agent.
- **Message field**: the field where you type a message.
- **Timeline**: the messages and the work of the agent, above the message field.
- **Card**: a box in the timeline that asks you a question.
- **Work panel**: the part at the right side that shows a file.

## Before you start

You need these things:

- A PC with Windows 10 or Windows 11, Git for Windows and a web browser.
- The zip file of the app. (This line can change with [issue 449](https://github.com/Kiriketsuki/raktar-code/issues/449).)
- The program `raktar-fake-agent.exe`. This is the **test agent**. It plays a fixed part, and it needs no account.
- For part 3, a public agent that speaks the [Agent Client Protocol](https://agentclientprotocol.com/) and can load an old conversation. It is on your PC, and it needs no more sign-in. Its guide names its program and its arguments. Write both down.

The person who asks you for this run gives you the zip file and the test agent. Both come from the same build. This person also names an agent for part 3.

Do this one time:

1. Make the folder `C:\raktar-check`. Unpack the zip file into `C:\raktar-check\app`. If an older folder `app` is there, delete it first.
2. Put `raktar-fake-agent.exe` into `C:\raktar-check`.
3. Open a command window: press the Windows key, type `cmd` and press Enter.
4. Copy these lines into the command window and press Enter:

   ```bat
   mkdir C:\raktar-check\project
   cd /d C:\raktar-check\project
   (echo one& echo two& echo three& echo four) > notes.md
   git init
   git add notes.md
   git -c user.name=check -c user.email=check@example.com commit -m start
   ```

5. Close the app if it runs. Press the Windows key and R, type `%LOCALAPPDATA%` and press Enter. If you see the folder `raktar-code`, change its name to `raktar-code-old`. The app then starts as for a new person.
6. Set the scale of your screen to 100 % and the colours of Windows to light.
7. Open the folder `C:\raktar-check\app`. Make a shortcut of `raktar.exe` on the desktop.

For the next short run with a new version of the app, do only the points 1, 2 and 5 again. For a new whole run, delete the folder `C:\raktar-check` first and do all points.

The test agent reads each message. It does one thing for each of these words:

| Your message | What the test agent does |
|:--|:--|
| `answer` | It writes a text with a list, a table, a block of code, a link and a file name. |
| `long` | It writes a long text for half a minute. |
| `ask` | It asks if it may run the command `echo hello`. After your yes it runs the command. |
| `file` | It asks if it may add a line to `notes.md`. After your yes it adds the line. |
| `wait` | It works until you stop it. |
| `remember` | It says if it knows this conversation, and it names your first message. |

## 1. The way of a new user

### Start the app and set up the agent

1. **S** Double-click the shortcut on the desktop.
   - One window opens, and no black command window. It shows the sign of the app first and then a welcome page. It is never empty, and no error shows. (08 B2, 08 B4, 07 B16, 01 B51)
2. Look at the upper edge of the window.
   - Windows shows no title bar of its own there. The buttons to minimize, to maximize and to close stand at the right end. (08 B9, 08 B10)
3. Drag the window by a free place of its upper edge.
   - The window follows the pointer. (08 B11, 07 B52)
4. **S** The welcome page has a row with the agent below its headline. Press the settings button in this row.
   - The settings open with a form. It has a switch and fields for the name, the program and its arguments. (07 B51, 15 B206)
5. Type `C:\raktar-check\project\notes.md` as the program and press Enter.
   - The page says that the agent has an error, and it says why. (06 B22, 15 B207)
6. **S** Type `C:\raktar-check\raktar-fake-agent.exe` as the program and press Enter.
   - In less than one minute the page says that the agent is ready. (06 B16, 06 B18)
7. **S** Press the button that adds a row below the arguments. Type `--by-hand=C:\raktar-check\sessions` into the new row and press Enter.
   - The form shows the new argument. The agent is ready again after a short check. (15 B208, 06 B31)
8. **S** Close the settings with the button at the right end of their header.
   - The welcome page shows the ready agent. Its main button, the last one on the page, is not grey any more. (07 B23, 07 B26, 07 B52, 15 B215)
9. **S** Press the main button at the end of the page.
   - The page asks you to add a project. (07 B25, 08 B44)

### Add a project

10. **S** Press the button that adds a project.
    - A field with a path opens, and the text cursor stands in it. (07 B41, 07 B42)
11. **S** Press the button that lets you choose a folder.
    - The folder dialog of Windows opens in front of the app. (07 B41, 07 B44)
12. **S** Choose the folder `C:\raktar-check\project`.
    - A new empty thread opens. The top bar shows a coloured tile with the letters PT and the name `project`. (07 B45, 08 B20, 07 B37)

### Send a message and read the answer

13. **S** Type `answer`, with no click before it.
    - The word stands in the message field. (10 B76)
14. **S** Press Enter.
    - Your message stands at the right side in a box. The message field is empty, and it stands at the lower end now. (08 B26, 10 B73, 11 B47)
15. Look at the timeline while the agent works.
    - The answer grows in steps, and a line counts the time of the work. (11 B21, 11 B23)
16. **S** Read the finished answer from its start.
    - You see bold and slanted words, a list with ticked boxes, a table and a block of coloured code. One line has Chinese signs and an emoji, with no empty box. No sign such as `**` or `|` stands in the text. (11 B48, 11 B49, 08 B69)
17. Press the copy button at the top of the block of code. Then open Notepad and paste.
    - Notepad gets the lines of the code and nothing else. (11 B61)
18. Press the link in the answer.
    - Your web browser opens the page of the link. (11 B50)
19. Press the file name `notes.md` in the answer.
    - The work panel opens at the right side. It shows the text of the file, and line 3 has a mark. (11 B59, 16 B15, 16 B19)
20. Send `long`. Scroll up while the text still grows.
    - The view stays at your place. A scroll bar shows this place, and a button leads to the end of the timeline. (11 B27, 11 B29, 08 B66)

### Answer a question

Wait until the agent has ended its work. If the button to the end of the timeline shows, press it.

21. **S** Open the list of the models and modes beside the send button. Choose the mode that asks first.
    - The name of this mode now stands beside the button. (10 B12, 10 B79)
22. **S** Send `ask`.
    - A card shows the command `echo hello`, a button to approve and a button to decline. The thread has a mark in the sidebar. (12 B2, 12 B3, 12 B5, 09 B8)
23. **S** Press the button to approve.
    - The card goes away. The agent writes that you said yes. (12 B7, 12 B11)
24. Send `file`.
    - A card names the file `notes.md`. (12 B2, 12 B3)
25. Press the button to decline.
    - The card goes away. The agent writes that the file did not change. (12 B7)
26. Send `file` again and approve it.
    - A row in the timeline says that the agent changed `notes.md`. (11 B15)
27. Open this row and press the name of the file.
    - The work panel shows one new line in the file. It stands out from the old lines. (11 B65, 16 B33)

### Stop the work

28. **S** Send `wait`.
    - The line with the time counts on. A stop button stands in the place of the send button. (11 B21, 10 B26)
29. **S** Press the stop button.
    - The work ends in less than ten seconds. A row says that a person stopped it. (13 B20, 11 B64)

### Close the app and start it again

**S** Type `this text stays` into the message field first. Do not send it. Then move the window to a corner of the screen and make it smaller.

30. **S** Close the window with the button at its upper right corner.
    - The window goes away. (08 B12)
31. **S** Press Ctrl, Shift and Esc. The Task Manager opens. Choose its page Details. If you see no pages, press More details first.
    - After ten seconds the list has no `raktar.exe`, no `raktar-server.exe` and no `raktar-fake-agent.exe`. (01 B33, 01 B34, 05 B103)
32. **S** Double-click the shortcut.
    - The window opens in the same corner and in the same size. No welcome page shows. The tile of the project has its old colour. (08 B8, 07 B19, 07 B39)
33. **S** Press your thread in the sidebar.
    - All messages are there. The message field holds `this text stays`. (09 B13, 14 B166)
34. **S** Send `remember` in place of this text.
    - The agent writes that it knows this conversation, and it names your first message. (05 B15)

## 2. The window, the screen and the connection

### No other window

35. **S** Send `ask`, approve it and look at the whole screen.
    - No black command window opens, not even for a moment. None opened in the steps before. (01 B51)
36. Minimize the window. Then double-click the shortcut again.
    - The same window comes to the front. The taskbar shows the app one time. (08 B57)

### The connection

37. Do not touch the PC for five minutes.
    - The app shows no message about a lost connection. (14 B3, 02 B168)
38. Let the PC sleep for one minute and wake it up. You can also close its lid.
    - 15 seconds after you are back, the app shows no message about a lost connection. (14 B141)
39. Send `answer`.
    - The answer starts at once, and the old messages are still there. (14 B8)

### Two scales of the screen

40. Set the scale of the screen to 150 % in the settings of Windows.
    - Text and buttons of the app are larger and sharp. Nothing covers another part, and no text is cut off. (08 B59)
41. Set the scale back to 100 %.
    - The app looks as before. (08 B59)

### Light and dark

Open your first thread and press the file name `notes.md` in the last answer. The work panel is open then.

42. Choose dark colours in the settings of Windows.
    - The app turns dark at once. The three window buttons are light now. (15 B12, 15 B13, 08 B10)
43. Send `ask`. Look at the last answer with its block of code, at the card and at the work panel.
    - All of them have dark colours, and you can read each text without effort. (15 B11)
44. Press the settings button at the lower left corner of the window. Choose the page for the look. Choose the light look there.
    - The app is light at once, and Windows stays dark. (09 B65, 15 B9, 15 B27)

### The keyboard only

The Tab key goes to the next part of the window. Shift with Tab goes back.

45. Put the mouse away and press Escape.
    - The settings close. (15 B215)
46. Hold Ctrl and press N.
    - A new empty thread opens, and the text cursor stands in the message field. (08 B29, 10 B76)
47. Press the Tab key until the mode below the message field has the keyboard. Press Enter, choose the mode that asks first with the arrow keys and press Enter.
    - You always see which part has the keyboard. The name of the new mode stands below the message field. (08 B60, 08 B61, 10 B12, 10 B79)
48. Type `ask`, with no other key before it, and press Enter.
    - The word goes into the message field. Then a card shows the command `echo hello`. (10 B91, 08 B26, 12 B2, 12 B3)
49. Go to the button to approve with the Tab key and press Enter.
    - The card goes away, and the agent goes on. (08 B60, 12 B7, 12 B11)
50. Type `wait`, with no other key before it, and press Enter. Then press Escape.
    - The word goes into the message field, and the work starts. Escape ends it. (10 B89, 08 B31, 08 B32, 08 B33, 13 B20)

### A sudden end

51. Send `wait` and open the Task Manager with Ctrl, Shift and Esc. On the page Details, press `raktar.exe` with the right mouse button and choose End task.
    - After ten seconds the Task Manager shows no `raktar-server.exe` and no `raktar-fake-agent.exe`. (01 B50)
52. Start the app again and open the same thread.
    - A row says that the server started again. (04 B120, 11 B67)

### A lost conversation

Close the app first. Delete the folder `C:\raktar-check\sessions` and start the app again.

53. Open your first thread and send `remember`.
    - A row says that the agent does not know the messages above it. The agent writes that it knows no earlier message. (05 B208, 05 B210)

## 3. A real agent

**S** Press the settings button at the lower left corner of the window and choose the page with the agent. Remove the row with `--by-hand` with the button in this row.

54. **S** Type the program that you wrote down and press Enter. Add one row for each of its arguments. Press Enter in each row.
    - In less than one minute the page says that the agent is ready, and it shows a version. (15 B207, 15 B208, 06 B16, 06 B18, 06 B38)
55. Close the settings. Open your first thread and send `Hello`.
    - A row says that the agent does not know the messages above it. Then the agent answers. (05 B208, 05 B210)
56. **S** Close the settings if they are open. Press the button for a new thread at the top of the sidebar. Open the list of the models beside the send button.
    - The list has the models of this agent. (09 B16, 06 B23, 10 B6)
57. **S** In the same list, choose the mode that asks first. Send `Write the file hello.txt with the word hello.`
    - Rows show what the agent does. Then a card names the file `hello.txt`. (11 B15, 12 B2, 12 B3)
58. **S** Approve it. Then open the folder `C:\raktar-check\project` in the Explorer.
    - The agent goes on. The folder has the file `hello.txt`. (12 B10, 12 B11)
59. Send `Count from 1 to 1000, one number in each line.` Press the stop button after some numbers.
    - The work ends. If it goes on for ten seconds, a notice offers an emergency stop. (13 B20, 13 B22)
60. Close the app, start it again and open the same thread. Send `Which file did you write for me?`
    - The answer names `hello.txt`. (05 B15)
61. Close the app. Open the Task Manager with Ctrl, Shift and Esc and look at its page Details.
    - After ten seconds the program that you wrote down is not there any more. (05 B103)

## After the checks

1. Close the app. Set the scale and the colours of your screen as you like them.
2. Delete the folder `raktar-code` in `%LOCALAPPDATA%`. It holds only the data of this run.
3. If you have the folder `raktar-code-old`, change its name back to `raktar-code`.
4. Keep the shortcut and the folder `C:\raktar-check` for the next run.

## Table for the results

Copy this table into a new comment of [issue 182](https://github.com/Kiriketsuki/raktar-code/issues/182). Write the version of the app and the version of Windows above it. For a short run, keep only the lines with the mark S.

| Step | Pass or fail | Note |
|:--|:--|:--|
| 1 S | | |
| 2 | | |
| 3 | | |
| 4 S | | |
| 5 | | |
| 6 S | | |
| 7 S | | |
| 8 S | | |
| 9 S | | |
| 10 S | | |
| 11 S | | |
| 12 S | | |
| 13 S | | |
| 14 S | | |
| 15 | | |
| 16 S | | |
| 17 | | |
| 18 | | |
| 19 | | |
| 20 | | |
| 21 S | | |
| 22 S | | |
| 23 S | | |
| 24 | | |
| 25 | | |
| 26 | | |
| 27 | | |
| 28 S | | |
| 29 S | | |
| 30 S | | |
| 31 S | | |
| 32 S | | |
| 33 S | | |
| 34 S | | |
| 35 S | | |
| 36 | | |
| 37 | | |
| 38 | | |
| 39 | | |
| 40 | | |
| 41 | | |
| 42 | | |
| 43 | | |
| 44 | | |
| 45 | | |
| 46 | | |
| 47 | | |
| 48 | | |
| 49 | | |
| 50 | | |
| 51 | | |
| 52 | | |
| 53 | | |
| 54 S | | |
| 55 | | |
| 56 S | | |
| 57 S | | |
| 58 S | | |
| 59 | | |
| 60 | | |
| 61 | | |
