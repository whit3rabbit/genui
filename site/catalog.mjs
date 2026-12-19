// Each entry is a complete program. Keep the featured component visible on the first frame.
export const catalog = {
  Col: `root = Col([
  Title("Three days in Kyoto", "lg"),
  Text("Start at the bamboo grove before the first train arrives."),
  Row([Badge("Day 1", "purple"), Caption("Arashiyama")])
], 2)`,
  Row: `root = Row([
  Icon("sun"), Title("Clear skies"), Spacer(), Badge("24 °C", "warning")
], 2, "center")`,
  Box: `root = Box([
  Title("Boarding soon"), Text("Gate A14 · 10:45 AM")
], "col", 1, 4, "purple", "lg", true)`,
  Grid: `root = Grid([
  Box([Label("Distance"), Title("8.4 km", "lg")], "col", 1, 3, "purple"),
  Box([Label("Time"), Title("46 min", "lg")], "col", 1, 3, "info"),
  Box([Label("Climb"), Title("124 m", "lg")], "col", 1, 3, "success")
], 3, 104, 2)`,
  Card: `root = Card([
  Row([Title("Kyoto to Tokyo"), Spacer(), Badge("Reserved", "success")]),
  Text("Shinkansen · Car 6 · Seat 12A"),
  Divider(),
  Row([Caption("Departure"), Spacer(), Label("9:30 AM")])
])`,
  Carousel: `root = Carousel([
  Card([Badge("Day 1", "purple"), Title("Kyoto"), Caption("Bamboo grove")]),
  Card([Badge("Day 2", "info"), Title("Osaka"), Caption("Street food tour")]),
  Card([Badge("Day 3", "success"), Title("Nara"), Caption("Deer park")])
], 176, 3)`,
  Popover: `root = Col([
  Title("Tokyo weather"),
  Popover("What is the UV index?", [
    Text("It measures the intensity of ultraviolet radiation.")
  ])
])`,
  Divider: `root = Col([Title("Order summary"), Divider(), Text("Two tickets · $38")])`,
  Spacer: `root = Row([Text("Subtotal"), Spacer(), Title("$72")])`,
  Title: `root = Col([Title("Reading list", "2xl"), Title("This week", "lg"), Title("Today", "sm")], 1)`,
  Text: `root = Col([
  Text("Your next train leaves at 9:30 AM.", "lg", "ink", "semibold"),
  Text("Platform 4 · Car 6", "sm", "muted")
], 1)`,
  Caption: `root = Col([Title("1,260 readers"), Caption("Updated 5 minutes ago")], 1)`,
  Label: `root = Col([Label("Meeting point"), Text("North exit of Kyoto Station")], 1)`,
  Badge: `root = Row([
  Badge("Booked", "success"), Badge("Pending", "warning"),
  Badge("Canceled", "danger"), Badge("New", "purple")
], 2, "center", "start", true)`,
  Link: `root = Col([Link("Read the quickstart", "quickstart.html")])`,
  List: `root = List(["Pick a route", "Choose a departure", "Reserve seats"], "number")`,
  ListItem: `root = List([
  ListItem("Kyoto", "Board at platform 12"),
  ListItem("Tokyo", "Exit through the north gate")
], "bullet", true)`,
  Markdown: `root = Markdown("## Packing list\\n\\nBring **one small bag** for the train.\\n\\n- Passport\\n- Rail pass\\n- Charger")`,
  Quote: `root = Quote("Meet me under the clock by the north exit.", "Travel notes")`,
  Code: `root = Code("const frame = stream.finish();\\nconsole.log(frame.root);", "javascript")`,
  Math: `root = Col([Caption("Pythagorean theorem"), Math("a^2 + b^2 = c^2")], 2, "center")`,
  Button: `root = Col([
  Text("Bookmarks: " + $count),
  Button("Add bookmark", @Set($count, $count + 1))
])
$count = 0`,
  IconButton: `root = Row([
  IconButton("minus", @Set($n, @Clamp($n - 1, 1, 8)), "Remove a guest"),
  Title(@Plural($n, "guest")),
  IconButton("plus", @Set($n, @Clamp($n + 1, 1, 8)), "Add a guest")
], 4, "center", "center")
$n = 2`,
  Pressable: `root = Pressable([
  Row([Title("Window seat"), Spacer(), Badge($chosen ? "Selected" : "Choose", "purple")])
], @Set($chosen, !$chosen), $chosen, 4)
$chosen = false`,
  Input: `root = Col([
  Input($name, "Name", "text", "Enter a name"),
  Title("Welcome, " + ($name == "" ? "traveler" : $name) + "!")
])
$name = "Ari"`,
  TextArea: `root = Col([
  TextArea($note, "Travel notes", "Write a note", 3),
  Caption("Preview"),
  Text($note)
])
$note = "Meet at the station at nine."`,
  Select: `root = Col([
  Select($city, ["Kyoto", "Osaka", "Tokyo"], "Destination"),
  Text("Showing trains to " + $city)
])
$city = "Kyoto"`,
  SegmentedControl: `root = Col([
  SegmentedControl($size, ["Small", "Medium", "Large"], true),
  Title($size == "Small" ? "$3" : $size == "Medium" ? "$4" : "$5", "lg")
])
$size = "Medium"`,
  Slider: `root = Col([
  Slider($tip, 0, 30, 5, "Tip", "%"),
  Title("Total: $" + @Round(40 * (1 + $tip / 100), 2))
])
$tip = 15`,
  Checkbox: `root = Col([
  Checkbox($packed, "Pack passport", true),
  Caption($packed ? "Ready to go" : "One item left")
])
$packed = false`,
  RadioGroup: `root = Col([
  RadioGroup($seat, ["Window", "Aisle", "No preference"], "Seat"),
  Caption("Selected: " + $seat)
])
$seat = "Window"`,
  DatePicker: `root = Col([
  DatePicker($start, "Check-in"),
  Caption($start == "" ? "Choose a date" : "Check-out: " + @AddDays($start, 3))
])
$start = "2027-04-08"`,
  Timer: `root = Col([
  Timer($seconds, "Tea timer"),
  Caption($seconds == 0 ? "Tea is ready" : "Steeping")
], 2, "center")
$seconds = 10`,
  Form: `root = Form([
  Input($email, "Email", "text", "you@example.com", {required: true, email: true}),
  Button("Check address", @Set($checked, $email)),
  Caption($checked == $email && $email != "" ? "Address looks valid" : "Checked locally")
])
$email = ""
$checked = ""`,
  Image: `root = Col([
  Image("assets/pipeline.svg", "Code becomes a UI through genui", 3.8, "lg", "contain"),
  Caption("An illustration bundled with the docs")
])`,
  Icon: `root = Row([
  Icon("sun", "lg"), Icon("cloud-sun", "lg"),
  Icon("cloud", "lg"), Icon("cloud-rain", "lg")
], 5, "center", "center")`,
  Table: `root = Table(["City", "Nights", "Status"], [
  ["Kyoto", 3, Badge("Booked", "success")],
  ["Osaka", 2, Badge("Pending", "warning")],
  ["Tokyo", 4, Badge("Booked", "success")]
])`,
  Chart: `root = Col([
  Title("Daily steps"),
  Chart("bar", days, "day", ["steps"])
])
days = [
  {day: "Mon", steps: 5200}, {day: "Tue", steps: 8900},
  {day: "Wed", steps: 6100}, {day: "Thu", steps: 9800},
  {day: "Fri", steps: 7500}
]`,
  Flashcard: `root = Flashcard("Arigatō", "Thank you", "Tap to flip")`,
  Celebration: `root = Col([
  Title($done ? "Trip planned!" : "Almost there"),
  Button($done ? "Start again" : "Finish planning", @Set($done, !$done)),
  Celebration($done)
], 3, "center")
$done = false`,
  Svg: `root = Svg([
  Circle(190, 30, 16, "warning"),
  Polygon("0,90 72,14 145,90", "chart1"),
  Polygon("65,90 145,36 220,90", "chart2")
], "0 0 220 100", "Mountains at sunrise")`,
  Circle: `root = Svg([
  Circle(88, 50, 40, "chart1"),
  Circle(132, 50, 40, "chart2", null, null, 0.7)
], "0 0 220 100", "Two intersecting circles")`,
  Ellipse: `root = Svg([
  Ellipse(110, 50, 94, 36, "none", "chart1", 3),
  Ellipse(110, 50, 62, 22, "chart2")
], "0 0 220 100", "Concentric ellipses")`,
  Rect: `root = Svg([
  Rect(15, 20, 190, 60, "surface", "chart1", 2, 1, 12),
  Rect(27, 32, 120, 36, "chart1", null, null, 1, 6)
], "0 0 220 100", "Progress meter")`,
  Line: `root = Svg([
  Line(20, 26, 160, 26, "chart1", 8),
  Line(20, 50, 200, 50, "chart2", 8),
  Line(20, 74, 110, 74, "warning", 8)
], "0 0 220 100", "Three measures")`,
  Path: `root = Svg([
  Path("M10 75 Q60 -35 110 50 T210 25", "none", "chart1", 5)
], "0 0 220 100", "Smooth curve")`,
  Polyline: `root = Svg([
  Polyline("10,80 50,46 90,63 130,18 170,42 210,20", "none", "chart2", 4)
], "0 0 220 100", "Elevation profile")`,
  Polygon: `root = Svg([
  Polygon("65,50 88,10 132,10 155,50 132,90 88,90", "chart1")
], "0 0 220 100", "Hexagon")`,
  SvgText: `root = Svg([
  Circle(110, 32, 18, "chart2"),
  SvgText("You are here", 110, 76, 15, "ink", "middle", "semibold")
], "0 0 220 100", "Map marker")`,
  G: `root = Svg([
  G([Rect(81, 21, 58, 58, "chart1"), Circle(110, 50, 12, "surface")],
    "rotate(45 110 50)")
], "0 0 220 100", "Diamond with a circular center")`,
};
