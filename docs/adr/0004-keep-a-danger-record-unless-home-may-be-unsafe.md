# Keep a danger record, unless home may be unsafe

Mayoli forgets what a child says, but a child may talk to the robot alone and say that they want to die, or that someone bullies them at school. So the server keeps these few words for 30 days, and an adult can read them on the family's computer with a code. It keeps nothing when the danger seems to come from home, or when someone hurts the child and it is not clear who, because that person could read the record.

## Considered Options

- **Keep nothing**: this is the simplest promise to a child. It is safe only if an adult always stays near, and we do not ask this of a family.
- **Alert a phone**: an adult can learn it sooner. Apple's push alerts need [a key that must stay private](https://developer.apple.com/documentation/usernotifications/establishing-a-token-based-connection-to-apns), so Creolabs would have to run a service, and V1 has none. Without it, an iPhone in practice shows the alert only when someone opens the app, and a family would trust an alarm that stays silent.
- **Keep the words unless the child names a parent**: an adult learns more. A violent parent could read "I am afraid to go home".
- **Let the child choose each time**: this respects the child most. A child who feels very bad would often say no.
- **Keep the whole conversation**: an adult gets more context, and also reads secrets that have nothing to do with the danger.
- **Judge each sentence alone, also after a danger at home**: there is nothing more to store. A child who fears a parent on Monday and wants to die on Tuesday would have Tuesday's words read by that parent.
- **Never keep a record again after a danger at home**: this is the safest if home is really dangerous. One mistake of the server would end the records for good, and the family would not know.

## Consequences

- What the child says decides. A wish to die has its own rule, because the child often gives no cause: the server keeps a record, unless the child links the wish to home. "Someone hits me" does not say who, so the server keeps nothing new, and earlier records stay. "I am afraid to go home" points to home, even without a name. The server then keeps nothing, erases every record and keeps no new one for 30 days, not even for a wish to die.
- The app shows nothing about these 30 days. The server must store their end date, so a person who searches the app's files could find it.
- The child hears the rule twice: before the first conversation and in the help reply. So the child can still say that the danger is at home.
- The server must guess where a danger comes from, and a wrong guess can hurt a child. The safety tests allow no failure on this point before a child talks to the robot.
- The record is not an alarm. A phone shows only that there is something to read on the computer, and an adult may read it days later. The page that a parent accepts says so.
- V1 uses only models on the family's computer, and the child hears that their words stay there. An online model needs a new decision and a new agreement.
