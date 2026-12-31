# Repair the status streak command

Input is a sequence of UTF-8 records separated by a line feed. A final line feed
ends the last record. A record counts as a success exactly when its bytes are
the two lowercase letters `ok`. Every other record breaks the streak, including
a blank record or one with leading or trailing spaces.

Print the one-based starting row and length of the longest consecutive run of
successes. When two runs tie, print the later run. With no successful record
print `0 0`. Output the two decimal numbers separated by one space and a final
line feed. The last record can be unterminated.

For example, the bytes spelled `ok\nok\nwait\nok\nok` give `4 2\n`.
Repair the two-file starter in your assigned language.
