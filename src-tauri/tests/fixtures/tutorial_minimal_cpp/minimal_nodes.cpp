#include <chrono>
#include <memory>
#include <string>
#include <vector>

#include "rclcpp/rclcpp.hpp"
#include "rclcpp_action/rclcpp_action.hpp"
#include "std_msgs/msg/string.hpp"
#include "geometry_msgs/msg/twist.hpp"
#include "example_interfaces/srv/add_two_ints.hpp"
#include "action_tutorials_interfaces/action/fibonacci.hpp"

using namespace std::chrono_literals;
using TwistMsg = geometry_msgs::msg::Twist;
using std_msgs::msg::String;

class MinimalCppTutorial : public rclcpp::Node {
public:
  using FibAction = action_tutorials_interfaces::action::Fibonacci;

  MinimalCppTutorial()
  : Node("minimal_cpp_tutorial", "/ugv")
  {
    this->declare_parameter("robot_frame", "odom");
    this->declare_parameter<int64_t>("queue_limit", static_cast<int64_t>(16));
    this->declare_parameter<double>("kp", 2.75);
    this->declare_parameter<bool>("verbose", false);
    this->declare_parameter<std::vector<int64_t>>("sectors", std::vector<int64_t>{10, 20, 30});

    publisher_ = this->create_publisher<String>("topic", 10);
    twist_sub_ = this->create_subscription<TwistMsg>(
      "/cmd_vel",
      rclcpp::SensorDataQoS(),
      [this](const TwistMsg::SharedPtr) {});
    latched_pub_ = create_publisher<std_msgs::msg::String>(
      "/latched_state",
      rclcpp::QoS(rclcpp::KeepLast(4)).best_effort().transient_local());

    srv_ = this->create_service<example_interfaces::srv::AddTwoInts>(
      "add_two_ints",
      [](const std::shared_ptr<example_interfaces::srv::AddTwoInts::Request>,
         std::shared_ptr<example_interfaces::srv::AddTwoInts::Response>) {});
    cli_ = this->create_client<example_interfaces::srv::AddTwoInts>("/upstream_adder");

    act_srv_ = rclcpp_action::create_server<FibAction>(
      this,
      "/fibonacci",
      nullptr,
      nullptr,
      nullptr);
    act_cli_ = rclcpp_action::create_client<FibAction>(this, "fib_remote");

    timer_ = this->create_wall_timer(500ms, [this]() { this->on_timer_control_tick(); });
    slow_timer_ = this->create_wall_timer(std::chrono::seconds(2), []() {});
  }

private:
  void on_timer_control_tick() {}

  rclcpp::Publisher<String>::SharedPtr publisher_;
  rclcpp::Subscription<TwistMsg>::SharedPtr twist_sub_;
  rclcpp::Publisher<String>::SharedPtr latched_pub_;
  rclcpp::Service<example_interfaces::srv::AddTwoInts>::SharedPtr srv_;
  rclcpp::Client<example_interfaces::srv::AddTwoInts>::SharedPtr cli_;
  rclcpp_action::Server<FibAction>::SharedPtr act_srv_;
  rclcpp_action::Client<FibAction>::SharedPtr act_cli_;
  rclcpp::TimerBase::SharedPtr timer_;
  rclcpp::TimerBase::SharedPtr slow_timer_;
};

class OutOfLineCppNode : public rclcpp::Node {
public:
  explicit OutOfLineCppNode(const std::string & dynamic_topic);

private:
  rclcpp::Publisher<std_msgs::msg::String>::SharedPtr dyn_pub_;
  rclcpp::Subscription<std_msgs::msg::String>::SharedPtr lit_sub_;
};

OutOfLineCppNode::OutOfLineCppNode(const std::string & dynamic_topic)
: Node("out_of_line_node")
{
  dyn_pub_ = this->create_publisher<std_msgs::msg::String>(dynamic_topic, 10);
  lit_sub_ = this->create_subscription<std_msgs::msg::String>(
    "/diagnostics_in",
    rclcpp::SystemDefaultsQoS(),
    [](const std_msgs::msg::String::SharedPtr) {});
}
