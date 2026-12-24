# Checks by hand

This script is for one person with a Windows PC. You do not need to know the code. It covers what an automatic test cannot show: a real screen, the real Windows and a real agent.

The whole run takes about 45 minutes. The results go into [issue 182](https://github.com/Kiriketsuki/raktar-code/issues/182). The table for them stands at the end of this page.

| Part | Steps | Minutes |
|:--|:--|--:|
| Before you start | | 7 |
| 1. The way of a new user | 1 to 34 | 16 |
| 2. The window, the screen and the connection | 35 to 52 | 15 |
| 3. A real agent | 53 to 60 | 7 |

## How to read a step

Each step names one thing to do. The line below it says what you must see. The signs in brackets, such as 08 B2, name a rule in the folder `docs/specs`. You do not need them.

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
- For part 3, a public agent that speaks the [Agent Client Protocol](https://agentclientprotocol.com/). It is on your PC, and it needs no more sign-in.

Do this one time:

1. Make the folder `C:\raktar-check`. Unpack the zip file into `C:\raktar-check\app`.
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

The test agent reads each message. It does one thing for each of these words:

| Your message | What the test agent does |
|:--|:--|
| `answer` | It writes a text with a list, a table, a block of code, a link and a file name. |
| `long` | It writes a long text for half a minute. |
| `ask` | It asks if it may run the command `echo hello`. |
| `file` | It asks if it may add a line to `notes.md`. |
| `wait` | It works until you stop it. |
| `remember` | It says if it knows this conversation. |

## 1. The way of a new user

### Start the app and set up the agent

1. Double-click the shortcut on the desktop.
   - You see one window. It shows the sign of the app first and then a welcome page. It is never empty, and no error shows. (08 B2, 08 B4, 07 B16)
2. Look at the upper edge of the window.
   - Windows shows no title bar of its own there. The buttons to minimize, to maximize and to close stand at the right end. (08 B9, 08 B10)
3. Drag the window by a free place of its upper edge.
   - The window follows the pointer. (08 B11, 07 B52)
4. Press the button that opens the settings of the agent.
   - A form opens. It has a switch and fields for the name, the program and its arguments. (07 B51, 15 B206)
5. Type `C:\raktar-check\project\notes.md` as the program and press Enter.
   - The page says that the agent has an error, and it says why. (06 B22, 15 B207)
6. Type `C:\raktar-check\raktar-fake-agent.exe` as the program and press Enter.
   - In less than 15 seconds the page says that the agent is ready. (06 B18)
7. Add one argument, type `--by-hand` into it and press Enter.
   - The form shows the new argument. The agent is ready again after a short check. (15 B208, 06 B31)
8. Close the settings with the button at the right end of their header.
   - The welcome page shows the ready agent. Its main button is not grey any more. (07 B23, 07 B26, 15 B215)
9. Press the main button.
   - The page asks you to add a project. (07 B25, 08 B44)

### Add a project

10. Press the button that adds a project.
    - A field with a path opens, and the text cursor stands in it. (07 B41, 07 B42)
11. Press the button for the folder dialog.
    - The folder dialog of Windows opens in front of the app. (07 B41, 07 B44)
12. Choose the folder `C:\raktar-check\project`.
    - A new empty thread opens. The top bar shows a coloured tile with the letters PT and the name `project`. (07 B45, 08 B20, 07 B37)

### Send a message and read the answer

13. Type `answer`, with no click before it.
    - The word stands in the message field. (10 B76)
14. Press Enter.
    - Your message stands at the right side in a box. The message field is empty, and it stands at the lower end now. (08 B26, 10 B73, 11 B47)
15. Look at the timeline while the agent works.
    - The answer grows in steps, and a line counts the time of the work. (11 B21, 11 B23)
16. Read the finished answer from its start.
    - You see bold and slanted words, a list with ticked boxes, a table and a block of coloured code. No sign such as `**` or `|` stands in the text. (11 B48, 11 B49)
17. Press the copy button of the block of code. Then paste into Notepad.
    - Notepad gets the lines of the code and nothing else. (11 B61)
18. Press the link in the answer.
    - Your web browser opens the page of the link. (11 B50)
19. Press the file name `notes.md` in the answer.
    - The work panel opens at the right side. It shows the text of the file, and line 3 has a mark. (11 B59, 16 B15, 16 B19)
20. Send `long`. Scroll up while the text still grows.
    - The view stays at your place, and a button to the end of the timeline shows. (11 B27, 11 B29)

### Answer a question

21. Open the list of the models and modes beside the send button. Choose the mode that asks first.
    - The name of this mode now stands beside the button. (10 B12, 10 B79)
22. Send `ask`.
    - A card shows the command `echo hello`, a button to approve and a button to decline. The thread has a mark in the sidebar. (12 B2, 12 B3, 12 B5, 09 B8)
23. Press the button to approve.
    - The card goes away. The agent writes that you said yes. (12 B7, 12 B11)
24. Send `file`.
    - A card names the file `notes.md`. (12 B2, 12 B3)
25. Press the button to decline.
    - The agent writes that you said no. (12 B7)
26. Send `file` again and approve it.
    - A row in the timeline says that the agent changed `notes.md`. (11 B15)
27. Open this row and press the name of the file.
    - The work panel shows one new line in the file. It stands out from the old lines. (11 B65, 16 B33)

### Stop the work

28. Send `wait`.
    - The line with the time counts on. A stop button stands in the place of the send button. (11 B21, 10 B26)
29. Press the stop button.
    - The work ends in less than ten seconds. A row says that a person stopped it. (13 B20, 11 B64)

### Close the app and start it again

Type `this text stays` into the message field first. Do not send it. Then move the window to a corner of the screen and make it smaller.

30. Close the window with the button at its upper right corner.
    - The window goes away. (08 B12)
31. Open the Task Manager and look at the list of details.
    - After ten seconds the list has no `raktar.exe`, no `raktar-server.exe` and no `raktar-fake-agent.exe`. (01 B33, 01 B34, 05 B103)
32. Double-click the shortcut.
    - The window opens in the same corner and in the same size. No welcome page shows. The tile of the project has its old colour. (08 B8, 07 B19, 07 B39)
33. Press your thread in the sidebar.
    - All messages are there. The message field holds `this text stays`. (09 B13, 14 B166)
34. Send `remember` in place of this text.
    - The agent writes that it knows this conversation. (05 B15)

## 2. The window, the screen and the connection

### One window only

35. Send `ask`, approve it and look at the whole screen.
    - No black command window opens, not even for a moment. (01 B51)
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
    - Text and buttons of the app are larger and sharp. Nothing covers another part, and no text is cut off. (08 B6, 08 B20)
41. Set the scale back to 100 %.
    - The app looks as before. (08 B6)

### Light and dark

42. Choose dark colours in the settings of Windows.
    - The app turns dark at once. The three window buttons are light now. (15 B12, 15 B13, 08 B10)
43. Send `ask` in your first thread. Look at the text, the block of code, the card and the work panel.
    - You can read each text without effort. (15 B11)
44. Choose the light look in the settings of the app. Their button stands at the lower end of the sidebar.
    - The app is light at once, and Windows stays dark. (09 B65, 15 B9, 15 B27)

### The keyboard only

45. Put the mouse away and press Escape.
    - The settings close. (15 B215)
46. Hold Ctrl and press N.
    - A new empty thread opens, and the text cursor stands in the message field. (08 B29, 10 B76)
47. Choose the mode that asks first. Use the Tab key, the arrow keys and Enter.
    - You always see which part has the keyboard. The name of the mode stands beside the button. (10 B12, 10 B79)
48. Type `ask` into the message field and press Enter. The Tab key brings you to the field.
    - A card shows the command `echo hello`. (08 B26, 12 B2)
49. Go to the button to approve with the Tab key and press Enter.
    - The card goes away, and the agent goes on. (12 B7, 12 B11)
50. Go back to the message field, send `wait` and press Escape.
    - The work ends. (08 B31, 08 B32, 13 B19)

### A sudden end

51. Send `wait`. End the task `raktar.exe` in the Task Manager while the agent works.
    - After ten seconds the Task Manager shows no `raktar-server.exe` and no `raktar-fake-agent.exe`. (01 B50)
52. Start the app again and open the thread.
    - A row says that the server started again. (04 B120, 11 B67)

## 3. A real agent

Use the public agent of your choice here. The name of its program and its arguments stand in its own guide.

53. Open the settings of the agent. Set the program and the arguments of the real agent.
    - In less than one minute the page says that the agent is ready, and it shows a version. If you must sign in first, the page says so. (06 B16, 06 B18, 06 B20)
54. Open your first thread again and send `Hello`.
    - A row says that the agent does not know the messages above. Then the agent answers. (05 B208, 05 B210)
55. Open a new thread and the list of the models.
    - The list has the models of this agent. (06 B23, 10 B6)
56. Choose the mode that asks first. Send `Write the file hello.txt with the word hello.`
    - Rows show what the agent does. Then a card names the file `hello.txt`. (11 B15, 12 B2, 12 B3)
57. Approve it.
    - The agent goes on. The folder `project` has the file `hello.txt`. (12 B10, 12 B11)
58. Send `Count from 1 to 1000, one number in each line.` Press the stop button after some numbers.
    - The work ends in less than ten seconds. (13 B20)
59. Close the app and start it again. Open the same thread and send `Which file did you write for me?`
    - The answer names `hello.txt`. (05 B15)
60. Close the app and look at the Task Manager.
    - After ten seconds no program of the agent is there any more. (05 B103)

## After the checks

1. Set the scale and the colours of your screen as you like them.
2. Delete the shortcut, the folder `C:\raktar-check` and the folder `raktar-code` in `%LOCALAPPDATA%`.
3. If you have the folder `raktar-code-old`, change its name back to `raktar-code`.

## Table for the results

Copy this table into a new comment of [issue 182](https://github.com/Kiriketsuki/raktar-code/issues/182). Write the version of the app and the version of Windows above it.

| Step | Pass or fail | Note |
|:--|:--|:--|
| 1 | | |
| 2 | | |
| 3 | | |
| 4 | | |
| 5 | | |
| 6 | | |
| 7 | | |
| 8 | | |
| 9 | | |
| 10 | | |
| 11 | | |
| 12 | | |
| 13 | | |
| 14 | | |
| 15 | | |
| 16 | | |
| 17 | | |
| 18 | | |
| 19 | | |
| 20 | | |
| 21 | | |
| 22 | | |
| 23 | | |
| 24 | | |
| 25 | | |
| 26 | | |
| 27 | | |
| 28 | | |
| 29 | | |
| 30 | | |
| 31 | | |
| 32 | | |
| 33 | | |
| 34 | | |
| 35 | | |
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
| 54 | | |
| 55 | | |
| 56 | | |
| 57 | | |
| 58 | | |
| 59 | | |
| 60 | | |
